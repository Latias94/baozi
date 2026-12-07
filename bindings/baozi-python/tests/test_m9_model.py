"""Exercise hard-surface modeling and diagnostic previews through the Python API."""

import json
import struct

import pytest

from baozi3d import BaoziCancelledError, BaoziLimitExceededError, CancellationToken, load_bytes, model
from baozi3d._baozi3d import compile_recipe_json


def test_unnamed_structural_digest_keeps_legacy_ids():
    box = model.Solid.box((2, 1, 2))
    assembly = model.Assembly().add(box).add(model.Solid.box((2, 1, 2))).add(box.translate(1, 0, 0))
    assert assembly.digest() == "605de8ad7aaee38918062dd24c439fe2df209d8384b532073ecd28d26a895f4d"


@pytest.mark.parametrize("explicit_first", [False, True])
def test_named_definitions_reserve_auto_names_in_templates_and_resolved_recipes(explicit_first):
    width = model.ParamRef("width")
    box = model.Solid.box((width, 1, 2))
    explicit = box.named("def_0")
    first, second = (explicit, box) if explicit_first else (box, explicit)
    assembly = model.Assembly(params={"width": model.Param.float(2)}).add(first).add(second)
    for source in (assembly.to_template_json(), assembly.to_recipe_json(params={"width": 3.0})):
        recipe = json.loads(source)
        assert recipe["defs"]["def_0"] == recipe["defs"]["def_1"]
        expected = ["def_0", "def_1"] if explicit_first else ["def_1", "def_0"]
        assert [root["source"] for root in recipe["roots"]] == expected


def test_same_explicit_name_shares_identical_definitions_and_rejects_conflicts():
    first = model.Solid.box((2, 1, 2)).named("panel")
    same = model.Solid.box((2, 1, 2)).named("panel")
    recipe = json.loads(model.Assembly().add(first).add(same).to_template_json())
    assert list(recipe["defs"]) == ["panel"]
    different = model.Solid.box((3, 1, 2)).named("panel")
    with pytest.raises(ValueError, match="conflicting definition 'panel'"):
        model.Assembly().add(first).add(different).to_template_json()


@pytest.mark.parametrize("radius_a,radius_b", [(1, 1.0), (1.0, 1)])
def test_explicit_definition_names_share_equal_numbers(radius_a, radius_b):
    first = model.Solid.sphere(radius_a).named("ball")
    second = model.Solid.sphere(radius_b).named("ball")
    assembly = model.Assembly().add(first).add(second)

    for encode in (assembly.to_template_json, assembly.to_recipe_json):
        recipe = json.loads(encode())
        assert list(recipe["defs"]) == ["ball"]
        assert [root["source"] for root in recipe["roots"]] == ["ball", "ball"]


def test_definition_name_collection_stops_at_the_node_budget(monkeypatch):
    def tree(depth):
        if depth == 0:
            return model.Solid.box((1, 1, 1)).named("leaf")
        return tree(depth - 1).union(tree(depth - 1))

    solid = tree(9)  # 1,023 separate expressions
    get_attribute = model.Solid.__getattribute__
    sources_read = 0

    def count_source_reads(node, name):
        nonlocal sources_read
        if name == "_sources":
            sources_read += 1
        return get_attribute(node, name)

    monkeypatch.setattr(model.Solid, "__getattribute__", count_source_reads)
    with pytest.raises(BaoziLimitExceededError, match="nodes"):
        solid.compile(budget={"max_nodes": 2})
    assert sources_read <= 2


def test_fixed_radial_arrays_keep_distinct_names():
    box = model.Solid.box((1, 1, 1))
    radial = box.array_radial(3, radius=2.0, rotate_items=False)
    assembly = model.Assembly().add(radial.named("array_a")).add(radial.named("array_b"))
    recipe = json.loads(assembly.to_template_json())
    assert recipe["defs"]["array_a"] == recipe["defs"]["array_b"]
    assert [root["source"] for root in recipe["roots"]] == ["array_a", "array_b"]


def test_isomorphic_named_boolean_operands_keep_independent_origins_and_seams():
    cutter = model.Solid.box((1, 4, 1)).translate(-1, 0, 0).named("cutter")
    paint = model.Material(base_color=(0.1, 0.2, 0.8, 1.0))
    faces, edges = model.FaceSelector, model.EdgeSelector

    def drill(origin):
        return model.Solid.box((4, 2, 4)).named(origin).difference(cutter)

    def finish(cut, origin):
        seam = edges.and_(edges.boolean_seam(), edges.on_seam(origin, "cutter"))
        return cut.bevel_edges(seam, 0.04, expect_non_empty=True).paint(paint, faces.from_part(origin))

    cut_a, cut_b = drill("blank_a"), drill("blank_b")
    unmatched = cut_b.bevel_edges(edges.on_seam("blank_a", "cutter"), 0.04, expect_count=0).paint(
        paint, faces.from_part("blank_a"),
    )
    scene = (model.Assembly().add(finish(cut_a, "blank_a")).add(finish(cut_b, "blank_b"), translate=(6, 0, 0))
             .add(unmatched, translate=(12, 0, 0)).compile().scene)
    scene.validate()
    assert sorted(len(mesh.primitives) for mesh in scene.meshes) == [1, 2, 2]


def test_inset_extrude_and_align_move_only_the_source_and_its_socket():
    faces = model.FaceSelector
    box = model.Solid.box((2, 2, 2))
    inset = box.inset_faces(faces.top(), 0.25, expect_count=1)
    raised = inset.extrude_faces(faces.tag("inset_cap"), 0.5, individual=True, expect_non_empty=True)
    source = raised.with_socket("mount", (0, 0, 0))
    target = box.with_socket("reference", (0, 0, 0)).translate(3, 4, -2)
    aligned = source.align(target, x=model.AxisAlign("max", "min", -0.5), y=model.AxisAlign("min", "max", 0.25))
    built = model.Assembly().add(aligned, name="moved").compile()
    quality = built.scene.quality()
    assert quality.is_watertight
    assert quality.signed_volume == pytest.approx(9.125)
    bounds = built.scene.compute_bounds()
    assert bounds is not None
    assert bounds.min == pytest.approx((-0.5, 5.25, -1.0))
    assert bounds.max == pytest.approx((1.5, 7.75, 1.0))
    assert list(built.sockets) == ["moved/mount"]
    assert built.sockets["moved/mount"]["origin"] == pytest.approx((0.5, 6.25, 0.0))


def test_semantic_selector_factories_encode_typed_recipe_values():
    box = model.Solid.box((2, 2, 2))
    faces, edges = model.FaceSelector, model.EdgeSelector
    face_selector = faces.top() | (faces.bottom() & ~faces.sides())
    face_recipe = json.loads(box.inset_faces(face_selector, 0.25).to_template_json())
    assert face_recipe["defs"]["def_1"]["selector"] == {"or": ["top", {"and": ["bottom", {"not": "sides"}]}]}
    edge_selector = edges.or_(edges.sharp(), edges.vertical(), edges.horizontal(), edges.top_rim(), edges.bottom_rim())
    edge_recipe = json.loads(box.bevel_edges(edge_selector, 0.25).to_template_json())
    assert edge_recipe["defs"]["def_1"]["selector"] == {
        "or": ["sharp", "vertical", "horizontal", "top_rim", "bottom_rim"],
    }


def test_normal_weighting_matches_across_modeling_entry_points():
    box = model.Solid.box((2, 1, 2))
    default = box.compile()
    assert box.compile(normal_weighting="triangle_area").build_key == default.build_key
    weighted = box.compile(normal_weighting="face_weighted")
    assert weighted.recipe_digest == default.recipe_digest
    assert weighted.build_key != default.build_key

    recipe = box.to_recipe_json()
    entries = [
        model.Assembly().add(box).compile(normal_weighting="face_weighted"),
        compile_recipe_json(recipe, normal_weighting="face_weighted"),
        model.compile_recipe_text(recipe, normal_weighting="face_weighted"),
        model.compile_recipe_text(model.format_recipe_bzi(recipe), normal_weighting="face_weighted"),
    ]
    assert all(entry.build_key == weighted.build_key for entry in entries)
    with pytest.raises(ValueError, match="normal_weighting"):
        box.compile(normal_weighting="unknown")


def test_preview_part_ids_and_dimensions_change_png_independently_of_overlays():
    box = model.Solid.box((0.2, 0.1, 0.15))
    built = (model.Assembly().add(box, name="housing").add(box, name="lid", translate=(0.25, 0, 0)).compile())
    options = {"width": 720, "height": 420, "show_overlay": False}
    clay = built.preview(mode="clay", **options)
    parts = built.preview(mode="part_id", **options)
    dimensions = built.preview(mode="part_id", show_dimensions=True, **options)
    assert dimensions.startswith(b"\x89PNG\r\n\x1a\n")
    assert struct.unpack_from(">II", dimensions, 16) == (720, 420)
    assert parts != clay
    assert dimensions != parts
    assert parts == built.scene.preview(mode="part_id", ssao=True, **options)


def test_preview_ssao_darkens_a_concave_crease_and_honors_limits():
    scene = load_bytes("crease.obj", b"""v -0.14 -0.1 0.11
v -0.14 0.1 0.11
v 0 -0.1 0
v 0 0.1 0
v 0.14 -0.1 0.11
v 0.14 0.1 0.11
f 1 3 4
f 1 4 2
f 3 5 6
f 3 6 4
""").scene
    options = {"width": 483, "height": 363, "show_overlay": False}
    assert scene.preview(ssao=True, **options) != scene.preview(**options)
    with pytest.raises(BaoziLimitExceededError):
        scene.preview(width=2049)
    token = CancellationToken()
    token.cancel()
    with pytest.raises(BaoziCancelledError):
        scene.preview(cancellation=token)
