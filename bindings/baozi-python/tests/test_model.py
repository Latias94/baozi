"""Exercise the modeling API through the native extension."""

import copy
import hashlib
import json
import math
import pickle
import struct
import tempfile
import tracemalloc
import unittest
from collections import UserDict
from dataclasses import FrozenInstanceError
from itertools import repeat
from pathlib import Path
from types import MappingProxyType

from baozi3d import (
    AuditReport, BaoziCancelledError, BaoziEvalError, BaoziLimitExceededError, CancellationToken,
    ContactMatingExemption, Scene, load_bytes,
)
from baozi3d import _baozi3d, model
from baozi3d._baozi3d import canonicalize_recipe_json, compile_recipe_json


BZI_TEMPLATE = """bzi 1
param width: float = 1m
param height: float = 1m
override width = 75cm
override height = 2m
body = box($width, $height, 50cm)
root {source: body}
"""


class ModelTests(unittest.TestCase):
    def test_v1_primitives_and_profile_construction(self):
        hole = [(-0.25, -0.25), (-0.25, 0.25), (0.25, 0.25), (0.25, -0.25)]
        profile = model.Profile2D.from_loops(model.Profile2D.rect(2, 2).outer, [hole])
        solids = [
            model.Solid.cylinder(1, 2, radius_top=0.5),
            model.Solid.cone(1, 2),
            model.Solid.sphere(1),
            model.Solid.capsule(0.5, 2),
            model.Solid.torus(1, 0.25),
            model.Solid.extrude(profile, 1),
            model.Solid.extrude(model.Profile2D.rounded_rect(2, 2, 0.2), 1),
            model.Solid.extrude(model.Profile2D.regular_polygon(1, 6), 1, top_chamfer=0.1),
            model.Solid.extrude(model.Profile2D.circle(1), 1),
            model.Solid.revolve([(0, -0.5), (1, -0.5), (1, 0.5), (0, 0.5)]),
        ]
        for solid in solids:
            with self.subTest(solid=solid):
                built = solid.compile()
                built.scene.validate()
                self.assertGreater(built.stats["triangles"], 0)
                self.assertEqual(built.recipe_digest, solid.digest())

    def test_bounded_geometry_iterables(self):
        outer = model.Profile2D.rect(2, 2).outer
        hole = [(-.25, -.25), (-.25, .25), (.25, .25), (.25, -.25)]
        profile = model.Profile2D.from_loops(iter(outer), (iter(row) for row in [hole]))
        self.assertEqual(profile, model.Profile2D.from_loops(outer, [hole]))
        line = [(0, 0, 0), (0, 1, 0)]
        self.assertEqual(model.Path3D.polyline(iter(line)), model.Path3D.polyline(line))
        self.assertEqual(model.Path3D.catmull_rom(iter(line), False, 2).points[-1], line[-1])
        for operation in (
            lambda: model.Profile2D.from_loops(repeat((0, 0))),
            lambda: model.Profile2D.from_loops(outer, repeat([])),
            lambda: model.Profile2D.from_loops(outer, [repeat((0, 0))]),
            lambda: model.Profile2D.from_loops(outer, [repeat((0, 0), 4096) for _ in range(2)]),
            lambda: _baozi3d._validate_polyline(repeat(line[0]), False),
            lambda: model.Path3D.polyline(repeat(line[0])),
            lambda: model.Path3D.catmull_rom(repeat(line[0]), False, 1),
            lambda: model.PathSpec.catmull_rom(repeat(line[0]), False, 1),
        ):
            with self.subTest(operation=operation), self.assertRaises(BaoziLimitExceededError) as limit:
                operation()
            self.assertEqual(limit.exception.code, "model.budget_exceeded")
        with self.assertRaises(ValueError):
            model.Path3D.polyline([repeat(0)])

    def test_asset_count_and_utf8_name_budgets_precede_compilation(self):
        scene = model.Solid.box((1, 1, 1)).compile().scene

        class Endless(dict):
            def items(self):
                return repeat(("part", scene))

        with self.assertRaises(BaoziLimitExceededError):
            model.check_recipe_bzi(BZI_TEMPLATE, cli_params=repeat(("width", "1m")), template_budget={"max_params": 2})
        for assets, budget in [(Endless(), {"max_nodes": 2}),
                               ({"雪" * 12: scene}, {"max_recipe_bytes": 32}),
                               ({"x" * 20: scene, "y" * 20: scene}, {"max_memory_bytes": 32})]:
            with self.subTest(budget=budget), self.assertRaisesRegex(BaoziLimitExceededError, "asset names"):
                compile_recipe_json("{}", assets=assets, budget=budget)

    def test_curve_samples_keep_native_f64_bits(self):
        controls = [(0.0, 0.0, 0.0), (1.0, 0.2, -0.1), (2.0, 0.7, 0.1), (3.0, 0.0, -0.0)]
        arc = ((0.1, 2.3, 0.0), 1.7, (0, 1, 0), (1, 0, 0), -360.0, 11)
        for constructor, native, args, count, closed in [
            (model.Path3D.arc, _baozi3d._path_arc, arc, 11, True),
            (model.Path3D.cubic_bezier, _baozi3d._path_cubic_bezier, (*controls, 7), 8, False),
            (model.Path3D.catmull_rom, _baozi3d._path_catmull_rom, (controls, False, 5), 16, False),
        ]:
            with self.subTest(constructor=constructor):
                path = constructor(*args)
                reference, reference_closed = native(*args)
                self.assertEqual(path.closed, reference_closed)
                self.assertEqual(path.closed, closed)
                self.assertEqual(len(path.points), count)
                self.assertEqual([struct.pack(">3d", *p) for p in path.points],
                                 [struct.pack(">3d", *p) for p in reference])
                with self.assertRaises(FrozenInstanceError):
                    path.closed = False
        # Dyadic checkpoints also verify the control point order independently of the binding.
        square = [(0, 0, 0), (0, 2, 0), (2, 2, 0), (2, 0, 0)]
        self.assertEqual(model.Path3D.cubic_bezier(*square, 2).points[1], (1, 1.5, 0))
        ring = model.Path3D.catmull_rom(square, True, 2)
        self.assertEqual(ring.points[::2], tuple(square))
        self.assertEqual(ring.points[1], (-0.25, 1, 0))
        with self.assertRaises(TypeError):
            model.Path3D.cubic_bezier(*controls, model.ParamRef("n"))
        with self.assertRaises(TypeError):
            model.Path3D.arc((model.ParamRef("x"), 0, 0), *arc[1:])

    def test_path_constructors_share_validation(self):
        for constructor in (model.Path3D, model.Path3D.polyline):
            with self.subTest(constructor=constructor):
                with self.assertRaises(model.BaoziModelError):
                    constructor([(0, 0, 0), (0, 0, 0)])
                with self.assertRaises(TypeError):
                    constructor([(0, 0, 0), (True, 0, 0)])
                self.assertEqual(constructor([(0, 0, 0), (1, 0, 0)]).points[1], (1.0, 0.0, 0.0))
                path = constructor([(0, 0, 0), (0, model.ParamRef("height"), 0)])
                sweep = model.Solid.sweep(model.Profile2D.rect(1, 1), path).with_params(height=model.Param.float(1))
                sweep.compile()
                with self.assertRaises(model.BaoziModelError):
                    sweep.compile(params={"height": 0.0})
        with self.assertRaises(TypeError):
            model.LoftSection(model.Profile2D.rect(1, 1), translate=(True, 0, 0))

    def test_m2_solids_have_expected_closed_geometry(self):
        profile = model.Profile2D.rect(2, 2)
        box = model.Solid.box((2, 2, 2))
        top = model.FaceSelector.facing((0, 1, 0))
        edges = model.EdgeSelector
        all_convex = edges.and_(edges.dihedral_angle_gt(45), edges.convex(), edges.not_(edges.concave()))
        width = 0.125
        for name, solid, triangles, volume in [
            ("sweep", model.Solid.sweep(profile, model.Path3D.polyline([(0, 0, 0), (0, 2, 0)]), scale_end=1), 12, 8),
            ("loft", model.Solid.loft([model.LoftSection(profile, seam_index=0),
                                      model.LoftSection(profile, translate=(0, 2, 0), seam_index=0)],
                                     resample_segments=4), 12, 8),
            ("closed shell", box.shell(0.25), 24, 8 - 1.5**3),
            ("tray", box.shell(0.25, open_faces=top, expect_count=1), 28, 8 - 1.5**2 * 1.75),
            ("bevel", box.bevel_edges(all_convex, width, expect_count=12), 44, 8 - 12*width**2 + 16/3*width**3),
            ("taper", box.taper("y", (1, 1), (0.5, 0.5), segments=8), 68, 14/3),
        ]:
            with self.subTest(op=name):
                report = solid.compile().scene.quality()
                self.assertTrue(report.is_watertight)
                self.assertEqual(report.triangle_count, triangles)
                self.assertAlmostEqual(report.signed_volume, volume)
        for solid, deform in [(box.twist("y", 30, segments=8), model.DeformKind.twist("y", 30)),
                              (box.bend("y", "x", 30, segments=8), model.DeformKind.bend("y", "x", 30))]:
            self.assertEqual(solid.digest(), box.deform(deform, segments=8).digest())
            quality = solid.compile().scene.quality()
            self.assertTrue(quality.is_watertight)
            self.assertEqual(quality.triangle_count, 68)
            self.assertAlmostEqual(quality.signed_volume, 8, delta=0.2)
        tagged = box.tag("lid", top)
        rim = edges.or_(edges.concave(), edges.face_tag("lid"))
        self.assertTrue(tagged.bevel_edges(rim, width, expect_count=4).compile().scene.quality().is_watertight)
        with self.assertRaises(model.BaoziModelError) as mismatch:
            tagged.bevel_edges(edges.face_tag("lid", "both"), width, expect_non_empty=True).compile()
        self.assertEqual(mismatch.exception.code, "model.selector_mismatch")

    def test_m8_l_bracket_bevels_concave_edge_and_saddle_corners(self):
        profile = model.Profile2D.from_loops([(0, 0), (6, 0), (6, 2), (2, 2), (2, 6), (0, 6)])
        height, width = 4, 0.2
        bracket = model.Solid.extrude(profile, height)
        base = bracket.compile().scene.quality()
        edges = model.EdgeSelector
        for segments in (3, 4):
            with self.subTest(segments=segments):
                concave = bracket.bevel_edges(
                    edges.concave(), width, segments=segments, expect_count=1,
                ).compile().scene.quality()
                self.assertTrue(concave.is_watertight)
                self.assertEqual(concave.triangle_count, base.triangle_count + 4 * segments)
                arc_area = segments * math.sin(math.pi / (2 * segments)) * width**2 / 2
                self.assertAlmostEqual(concave.signed_volume, base.signed_volume + height * (width**2 - arc_area))

                # The concave fold meets two convex rim edges at each end.
                rounded = bracket.bevel_edges(
                    edges.all(), width, segments=segments, expect_count=18,
                ).compile().scene.quality()
                self.assertTrue(rounded.is_watertight)
                self.assertEqual(rounded.inconsistent_winding_edges, 0)
                self.assertGreater(rounded.triangle_count, concave.triangle_count)
                self.assertLess(rounded.signed_volume, base.signed_volume)

    def test_m8_bevel_preserves_hole_in_plate(self):
        profile = model.Profile2D.from_loops(
            [(0, 0), (10, 0), (10, 8), (0, 8)],
            [[(2, 2), (2, 4), (3.5, 4), (3.5, 2)]],
        )
        plate = model.Solid.extrude(profile, 4)
        volume = plate.compile().scene.quality().signed_volume
        edges = model.EdgeSelector
        rim = edges.and_(edges.face_tag("cap_top"), edges.dihedral_angle_gt(1))
        for segments in (3, 4):
            with self.subTest(segments=segments):
                scene = plate.bevel_edges(rim, 0.2, segments=segments, expect_count=8).compile().scene
                quality = scene.quality()
                self.assertTrue(quality.is_watertight)
                self.assertLess(quality.signed_volume, volume)
                positions = {
                    line
                    for line in scene.export_bytes("plate.obj").bytes.decode("utf-8").splitlines()
                    if line.startswith("v ")
                }
                # A closed triangulated solid with one through-hole has Euler characteristic zero.
                self.assertEqual(2 * len(positions), quality.triangle_count)

    def test_m8_bevel_rejects_colliding_concave_fillets(self):
        profile = model.Profile2D.from_loops(
            [(0, 0), (5, 0), (5, 4), (3, 4), (3, 1), (2, 1), (2, 4), (0, 4)],
        )
        channel = model.Solid.extrude(profile, 5)
        selector = model.EdgeSelector.concave()
        for segments in (3, 4):
            with self.subTest(segments=segments):
                valid = channel.bevel_edges(selector, 0.2, segments=segments, expect_count=2)
                self.assertTrue(valid.compile().scene.quality().is_watertight)
                colliding = channel.bevel_edges(selector, 0.6, segments=segments, expect_count=2)
                with self.assertRaisesRegex(model.BaoziModelError, "bevel leaves insufficient clearance") as failure:
                    colliding.compile()
                self.assertEqual(failure.exception.code, "model.invalid_recipe")

    def test_template_markers_and_resolved_recipe_identity(self):
        width = model.ParamRef("width")
        count = model.ParamRef("count")
        part = model.Solid.box((width, 1, 1)).array_linear(count, (width / 2, 0, 0))
        assembly = model.Assembly(params={
            "width": model.Param.float(2.0, min=1, max=4), "count": model.Param.int(2),
            "ground": model.Param.bool(False), "label": model.Param.str("pair"), "unused": model.Param.int(0),
        }).add(part, name=model.ParamRef("label"), ground=model.ParamRef("ground"), translate=(0, -width, 0))
        template = assembly.to_template_json()
        wire = json.loads(template)
        self.assertEqual(wire["params"]["count"], {"type": "int", "default": 2})
        self.assertEqual(wire["defs"]["def_0"]["size"][0], {"$param": "width"})
        self.assertEqual(wire["defs"]["def_1"]["step"][0], {"$expr": "width / 2"})
        for w, n, ground, label in [(2.0, 2, False, "pair"), (3.0, 4, True, "other")]:
            params = UserDict(width=w, count=n, ground=ground, label=label, unused=123)
            literal = model.Assembly().add(model.Solid.box((w, 1, 1)).array_linear(n, (w / 2, 0, 0)),
                                           name=label, ground=ground, translate=(0, -w, 0))
            canonical, digest = canonicalize_recipe_json(template, params=params)
            self.assertEqual(canonical, literal.to_recipe_json())
            self.assertEqual(assembly.to_recipe_json(params=params), canonical)
            self.assertEqual(assembly.digest(params=params), literal.digest())
            self.assertEqual(assembly.compile(params=params).recipe_digest, digest)
            self.assertEqual(compile_recipe_json(template, params=params).build_key, literal.compile().build_key)
        self.assertEqual(assembly.digest(), assembly.digest(params={"unused": 123, "width": 2.0}))
        for invalid in [{"count": True}, {"ground": 1}, {"width": 1}, {"width": 4.1}, {"unknown": 0}]:
            for entry in (assembly.to_recipe_json, assembly.compile, assembly.digest):
                with self.subTest(invalid=invalid, entry=entry), self.assertRaises(model.BaoziModelError):
                    entry(params=invalid)

    def test_parameterized_m2_nodes_match_literal_graph(self):
        def build(height, wall, count, **declarations):
            profile = model.Profile2D.rect(2, 2)
            path = model.Path3D.polyline([(0, 0, 0), (0, height, 0)], up_hint=(1, 0, 0))
            loft = model.Solid.loft([model.LoftSection(profile), model.LoftSection(profile, translate=(0, height, 0))],
                                    resample_segments=count)
            box = model.Solid.box((2, height, 2))
            return (model.Assembly(params=declarations).add(model.Solid.sweep(profile, path))
                    .add(loft.twist("y", height, segments=count))
                    .add(box.shell(wall, open_faces=model.FaceSelector.facing((0, 1, 0)), expect_count=1))
                    .add(box.bevel_edges(model.EdgeSelector.dihedral_angle_gt(height), wall, expect_count=count * 3)))

        assembly = build(model.ParamRef("h"), model.ParamRef("w"), model.ParamRef("n"),
                         h=model.Param.float(2.), w=model.Param.float(.25), n=model.Param.int(4))
        literal = build(3., .125, 4)
        params = {"h": 3., "w": .125}
        self.assertEqual(assembly.to_recipe_json(params=params), literal.to_recipe_json())
        self.assertEqual(assembly.compile(params=params).build_key, literal.compile().build_key)

    def test_parameter_declarations_validate_value_types(self):
        for kind, default, bounds in [
            ("int", True, {}), ("int", 1.0, {}), ("int", 1, {"min": True}),
            ("int", 1, {"max": 2.5}), ("float", False, {}), ("float", "1", {}),
            ("float", 1, {"max": False}), ("bool", 1, {}), ("bool", True, {"min": 0}),
            ("string", False, {}), ("string", "a", {"max": 1}),
        ]:
            with self.subTest(kind=kind, default=default, bounds=bounds), self.assertRaises(TypeError):
                model.ParamDecl(kind, default, **bounds)
        with self.assertRaises(TypeError):
            model.Param.int(True)
        with self.assertRaises(TypeError):
            model.Param.float(1, min=False)

    def test_unsigned_seed_parameters_keep_all_64_bits(self):
        seed = model.ParamRef("seed")
        dark, light = (0, 0, 0, 1), (1, 1, 1, 1)

        def assembly(value, declarations):
            return (model.Assembly(params=declarations)
                    .add_texture("brush", model.Texture.brushed_metal(8, 8, dark, light, 4, seed=value))
                    .add(model.Solid.box((1, 1, 1)), material=model.Material(base_color_texture="brush")))

        template = assembly(seed, {"seed": model.ParamDecl("uint", 7, min=0, max=2**64-1)})
        self.assertEqual(model.Param.uint(7, min=0, max=2**64-1), template.params["seed"])
        for value in (0, 7, 2**63-1, 2**63, 2**64-1):
            with self.subTest(value=value):
                literal = assembly(value, {})
                canonical, digest = _baozi3d.canonicalize_recipe_json(template.to_template_json(), params={"seed": value})
                self.assertEqual(json.loads(canonical)["textures"]["brush"]["seed"], value)
                self.assertEqual(digest, literal.digest())
                self.assertEqual(template.compile(params={"seed": value}).build_key, literal.compile().build_key)
        for value in (-1, 2**64, True, 7.0, "7"):
            with self.subTest(value=value), self.assertRaises((model.BaoziModelError, OverflowError)):
                _baozi3d.compile_recipe_json(template.to_template_json(), params={"seed": value})
        for value in (-1, 2**64):
            with self.subTest(value=value), self.assertRaises(ValueError):
                model.ParamDecl("uint", value)
        signed = model.Solid.box((1, 1, 1)).with_params(seed=model.Param.int(-7))
        for value in (-2**63, -7, 2**63-1):
            signed.compile(params={"seed": value})
        with self.assertRaises((model.BaoziModelError, OverflowError)):
            signed.compile(params={"seed": 2**63})

    def test_duplicate_parameter_declarations_must_agree(self):
        box = model.Solid.box((1, 1, 1))
        numeric = model.Param.int(1)
        boolean = model.Param.bool(True)
        for first, second in [(numeric, boolean), (boolean, numeric)]:
            with self.assertRaisesRegex(ValueError, "conflicting parameter declaration 'n'"):
                box.with_params(n=first).with_params(n=second).to_template_json()
            with self.assertRaisesRegex(ValueError, "conflicting parameter declaration 'n'"):
                model.Assembly(params={"n": first}).add(box.with_params(n=second)).to_template_json()
        self.assertEqual(box.with_params(n=numeric).with_params(n=numeric).digest(), box.digest())
        # A declaration loaded from an older pickle can bypass the constructor's checks.
        legacy = model.Param.int(1)
        object.__setattr__(legacy, "default", True)
        with self.assertRaisesRegex(ValueError, "conflicting parameter declaration 'n'"):
            model.Assembly(params={"n": legacy}).add(box.with_params(n=numeric)).to_template_json()

    def test_assembly_can_be_copied_and_pickled(self):
        for params in ({}, {"n": model.Param.int(2)}):
            assembly = (model.Assembly("copied", params=params).add(model.Solid.box((1, 1, 1)), name="box")
                        .add_animation("box", "rise", "translation", [(0, (0, 0, 0)), (1, (0, 1, 0))]))
            for restore in (copy.deepcopy, lambda value: pickle.loads(pickle.dumps(value))):
                with self.subTest(params=params, restore=restore):
                    restored = restore(assembly)
                    self.assertIsInstance(restored.params, MappingProxyType)
                    self.assertEqual(restored.to_template_json(), assembly.to_template_json())
                    self.assertEqual(restored.compile().build_key, assembly.compile().build_key)

    def test_anonymous_material_identity_matches_resolved_values(self):
        box = model.Solid.box((2, 2, 2))
        v = model.ParamRef("v")
        assembly = model.Assembly(params={"v": model.Param.float(0)}).add(
            box.paint(model.Material(metallic=v * 2)), material=model.Material(metallic=v * 2))
        for value in (0.25, 0.1):
            material = model.Material(metallic=value * 2)
            literal = model.Assembly().add(box.paint(material), material=material)
            params = {"v": value}
            recipe = assembly.to_recipe_json(params=params)
            expected = literal.to_recipe_json()
            self.assertEqual(json.loads(recipe)["materials"].keys(), json.loads(expected)["materials"].keys())
            self.assertEqual(recipe, expected)
            self.assertEqual(assembly.digest(params=params), literal.digest())
            self.assertEqual(assembly.compile(params=params).build_key, literal.compile().build_key)

    def test_legacy_anonymous_material_names_are_frozen(self):
        box = model.Solid.box((1, 1, 1))
        defaults = dict(emissive_strength=1, ior=1.5, transmission=0, clearcoat=0,
                        clearcoat_roughness=0, unlit=False, alpha_mode="opaque",
                        normal_scale=1, occlusion_strength=1)
        for factors, expected in [
            ({}, "material_dd2cdf511324876a1b8e34441ee2de3b1ef2b98fa23b6bfb70550c0cb13d906c"),
            (dict(base_color=(1, .25, 0, 1), metallic=.3),
             "material_955db0f30bce3aa1337e505409ed4a23b6c2a4c911d29957f744c1f80184c57f"),
        ]:
            literal = model.Assembly().add(box, material=model.Material(**factors))
            explicit = literal.add(box, material=model.Material(**factors, **defaults))
            template = json.loads(explicit.to_template_json())
            self.assertEqual(list(template["materials"]), [expected])
            self.assertEqual(set(template["materials"][expected]),
                             {"base_color", "metallic", "roughness", "emissive", "double_sided"})
            self.assertEqual([root["material"] for root in template["roots"]], [expected, expected])

    def test_m4_material_names_use_wire_f32_precision(self):
        box = model.Solid.box((1, 1, 1))
        delta = 2**-30
        default = model.Assembly().add(box, material=model.Material())
        almost_default = model.Assembly().add(box, material=model.Material(
            ior=1.5 + delta, emissive_strength=1 + delta, normal_scale=1 + delta,
            occlusion_strength=1 + delta, transmission=2**-160, clearcoat_roughness=2**-160,
        ))
        self.assertEqual(default.to_template_json(), almost_default.to_template_json())
        self.assertEqual(default.digest(), almost_default.digest())

        def colored(amount, cutoff, offset, scale, rotation, declarations):
            return (model.Assembly(params=declarations)
                    .add_texture("paint", model.Texture.checker(4, 4, (0, 0, 0, 1), (1, 1, 1, 1), (2, 2)))
                    .add(box, material=model.Material(clearcoat=amount, alpha_mode=model.AlphaMode.mask(cutoff),
                        base_color_texture=model.TextureSlot("paint", offset=(offset, 0),
                            rotation_deg=rotation, scale=(scale, 1)))))

        exact = colored(.5, .5, .25, 1, 12, {})
        rounded = colored(.5 + delta, .5 + delta, .25 + delta, 1 + delta, 12 + delta, {})
        self.assertEqual(exact.to_template_json(), rounded.to_template_json())
        self.assertEqual(exact.compile().build_key, rounded.compile().build_key)
        symbolic = colored(model.ParamRef("factor"), .5, .25, 1, 12, {"factor": model.Param.float(.5)})
        self.assertEqual(symbolic.compile(params={"factor": .5 + delta}).build_key, exact.compile().build_key)

    def test_parameterized_m4_material_preserves_values_and_identity(self):
        transmission = model.ParamRef("transmission")
        texture = model.ParamRef("texture")
        solid = model.Solid.box((1, 1, 1))

        def build(amount, texture_name, offset, unlit, declarations):
            slot = model.TextureSlot(texture_name, offset=(offset, .13), rotation_deg=12)
            paint = model.Material(
                transmission=amount, ior=1.25, clearcoat=.7, clearcoat_roughness=.15,
                unlit=unlit, alpha_mode=model.AlphaMode.mask(offset), emissive_strength=2,
                base_color_texture=slot, metallic_roughness_texture="packed",
                normal_texture="normals", normal_scale=1.5,
                emissive_texture=slot, occlusion_texture="packed", occlusion_strength=.6,
            )
            return (model.Assembly(params=declarations)
                    .add_texture("coat", model.Texture.checker(4, 4, (1, 1, 1, 1), (0, 0, 0, 1), (2, 2)))
                    .add_texture("packed", model.Texture.metallic_roughness(4, 4, .8, .4, .2))
                    .add_texture("normals", model.Texture.normal_map(4, 4, model.ScalarPattern.sine((1, 1))))
                    .add(solid.paint(paint)).add(solid, translate=(2, 0, 0), material=model.Material(transmission=.3)))

        templated = build(transmission, texture, transmission / 2, model.ParamRef("unlit"), {
            "transmission": model.Param.float(.3), "texture": model.Param.str("coat"),
            "unlit": model.Param.bool(False),
        })
        literal = build(.3, "coat", .15, True, {})
        overrides = {"unlit": True}
        recipe = templated.to_recipe_json(params=overrides)
        self.assertEqual(recipe, literal.to_recipe_json())
        self.assertEqual(templated.compile(params=overrides).build_key, literal.compile().build_key)
        materials = list(json.loads(recipe)["materials"].values())
        self.assertEqual(len(materials), 2)
        coated = next(value for value in materials if "base_color_texture" in value)
        self.assertAlmostEqual(coated["transmission"], .3)
        self.assertAlmostEqual(coated["clearcoat"], .7)
        self.assertAlmostEqual(coated["occlusion_strength"], .6)
        self.assertEqual(coated["normal_texture"]["texture"], "normals")
        self.assertTrue(coated["unlit"])
        simple = model.Assembly(params={"t": model.Param.float(.3)}).add(
            solid, material=model.Material(transmission=model.ParamRef("t")))
        plain = model.Assembly().add(solid, material=model.Material())
        self.assertEqual(simple.to_recipe_json(params={"t": 0.0}), plain.to_recipe_json())

    def test_resolved_identity_reads_each_override_once(self):
        class Overrides(UserDict):
            def __getitem__(self, key):
                value = self.data[key]
                self.data[key] = 0.0
                return value

        box = model.Solid.box((2, 2, 2))
        template = box.paint(model.Material(metallic=model.ParamRef("v"))).with_params(v=model.Param.float(0))
        literal = box.paint(model.Material(metallic=0.5))
        self.assertEqual(template.compile(params=Overrides(v=0.5)).build_key, literal.compile().build_key)

    def test_resolved_definitions_share_normalized_children(self):
        box = model.Solid.box((2, 2, 2))
        wall = box.shell(0.25).mirror("x")
        template = model.Assembly(params={"w": model.Param.float(0.125)}).add(
            box.shell(model.ParamRef("w")).mirror("x")).add(wall)
        literal = model.Assembly().add(wall).add(wall)
        params = {"w": 0.25}
        recipe = template.to_recipe_json(params=params)
        self.assertEqual(len(json.loads(recipe)["defs"]), 3)
        self.assertEqual(recipe, literal.to_recipe_json())
        self.assertEqual(template.digest(params=params), literal.digest())
        self.assertEqual(template.compile(params=params).build_key, literal.compile().build_key)

    def test_symbolic_radial_offset_matches_literal_radius(self):
        box = model.Solid.box((2, 2, 2))
        radius = model.ParamRef("r")
        radial = box.array_radial(2, radius=radius).with_params(r=model.Param.float(3))
        for value in (0.0, 3.0):
            literal = box.array_radial(2, radius=value)
            params = {"r": value}
            self.assertEqual(radial.to_recipe_json(params=params), literal.to_recipe_json())
            self.assertEqual(radial.digest(params=params), literal.digest())
            self.assertEqual(radial.compile(params=params).build_key, literal.compile().build_key)
        mixed = model.Assembly().add(radial).add(box.translate(radius, 0, 0))
        literal_assembly = model.Assembly().add(box.array_radial(2)).add(box.translate(0, 0, 0))
        self.assertEqual(mixed.to_recipe_json(params={"r": 0.0}), literal_assembly.to_recipe_json())

    def test_checked_expression_arithmetic_and_large_integer_override(self):
        large = model.ParamRef("large")
        delta = large - 2**53
        box = model.Solid.box((delta, model.round(2.5), model.round(-2.5) * -1)).with_params(
            large=model.Param.int(2**53 + 1))
        literal = model.Solid.box((1, 3, 3))
        self.assertEqual(box.digest(), literal.digest())
        self.assertEqual(box.compile(params={"large": 2**53 + 1}).recipe_digest, literal.digest())
        self.assertEqual(box.to_recipe_json(params={"large": 2**53 + 2}), model.Solid.box((2, 3, 3)).to_recipe_json())
        x = model.ParamRef("x")
        exprs = [model.clamp(model.abs_(-x), 1, 5), model.floor(10 / x) + model.ceil(x / 2),
                 model.max_(2 * x, 1) - model.min_(5 - x, 3)]
        self.assertEqual(model.Solid.box(exprs).with_params(x=model.Param.int(4)).digest(),
                         model.Solid.box((4, 4, 7)).digest())
        with self.assertRaises(model.BaoziModelError):
            model.Solid.box((large + 0.0, 1, 1)).with_params(large=model.Param.int(2**53 + 1)).digest()

    def test_native_recipe_identity_and_errors(self):
        recipe = model.Solid.box((1, 1, 1)).translate(-0.0, 0, 0).to_recipe_json()
        canonical, digest = canonicalize_recipe_json(recipe)
        self.assertEqual(canonical, recipe)
        self.assertEqual(digest, hashlib.sha256(recipe.encode()).hexdigest())
        self.assertEqual(compile_recipe_json(recipe).recipe_digest, digest)
        self.assertEqual(recipe, model.Solid.box((1, 1, 1)).translate(0, 0, 0).to_recipe_json())
        for malformed, code in [
            ('{"schema_version":2}', "model.unsupported_schema_version"),
            ('{"schema_version":1,"schema_version":1}', "model.duplicate_name"),
            ('{"schema_version":1,"defs":{"a":{"op":"box","other":1}}}', "model.invalid_recipe"),
        ]:
            with self.subTest(code=code), self.assertRaises(model.BaoziModelError) as invalid:
                canonicalize_recipe_json(malformed)
            self.assertEqual(invalid.exception.code, code)
        with self.assertRaises(BaoziLimitExceededError):
            canonicalize_recipe_json(recipe, budget={"max_recipe_bytes": 1})
        with self.assertRaises(ValueError):
            compile_recipe_json(recipe, budget={"unknown": 1})

    def test_parse_bzi_resolves_and_overlays_parameters(self):
        canonical = model.parse_bzi_to_recipe_json(BZI_TEMPLATE)
        self.assertEqual(canonical, canonicalize_recipe_json(canonical)[0])
        self.assertEqual(json.loads(canonical)["defs"]["body"]["size"], [0.75, 2.0, 0.5])
        self.assertEqual(model.parse_bzi_to_recipe_json(BZI_TEMPLATE, params={}), canonical)
        overlaid = model.parse_bzi_to_recipe_json(BZI_TEMPLATE, params=UserDict(width=1.25))
        self.assertEqual(json.loads(overlaid)["defs"]["body"]["size"], [1.25, 2.0, 0.5])
        self.assertNotIn("params", json.loads(overlaid))

    def test_bzi_caller_overrides_precede_expression_resolution(self):
        template = """bzi 1
param d: float = 0.0
part = box($(1 / d), 1, 1)
root {source: part}
"""
        for source in (template, template + "override d = 0.0\n"):
            with self.subTest(source=source):
                params = {"d": 2.0}
                canonical = model.parse_bzi_to_recipe_json(source, params=params)
                self.assertEqual(json.loads(canonical)["defs"]["part"]["size"], [0.5, 1.0, 1.0])
                compiled = model.compile_recipe_text(source, params=params)
                self.assertEqual(compiled.build_key, compile_recipe_json(canonical).build_key)

        valid = template.replace("= 0.0", "= 2.0")
        for entry in (model.parse_bzi_to_recipe_json, model.compile_recipe_text):
            with self.subTest(entry=entry):
                with self.assertRaisesRegex(model.BaoziModelError, "3:16:.*division by zero") as error:
                    entry(valid, params={"d": 0.0})
                self.assertTrue(error.exception.message.startswith("3:16: "))
                self.assertEqual(error.exception.code, "model.invalid_recipe")

    def test_parse_bzi_bounds_expanded_canonical_json(self):
        source = "bzi 1\n"
        canonical = model.parse_bzi_to_recipe_json(source)
        size = len(canonical.encode("utf-8"))
        self.assertGreater(size, 20)
        with self.assertRaises(BaoziLimitExceededError) as limit:
            model.parse_bzi_to_recipe_json(source, budget={"max_recipe_bytes": 20})
        self.assertEqual(limit.exception.code, "model.budget_exceeded")
        self.assertEqual(model.parse_bzi_to_recipe_json(source, budget={"max_recipe_bytes": size}), canonical)

    def test_recipe_input_budgets_count_utf8_before_encoding(self):
        class StringSubclass(str):
            def __len__(self):
                raise AssertionError("recipe intake must use the built-in string length")

            def __getitem__(self, key):
                raise AssertionError("recipe intake must use built-in string slicing")

        for entry in (model.parse_bzi_to_recipe_json, model.compile_recipe_text,
                      model.format_recipe_bzi, canonicalize_recipe_json, compile_recipe_json):
            for source in ("a" * 17, "袋" * 6, "😀" * 5, " " * 16 + "\ud800"):
                with self.subTest(entry=entry, source=source):
                    with self.assertRaises(BaoziLimitExceededError) as limit:
                        entry(StringSubclass(source), budget={"max_recipe_bytes": 16})
                    self.assertEqual(limit.exception.code, "model.budget_exceeded")

        # An oversized suffix must be detected before it is copied. The valid
        # prefix also exercises slices crossing ASCII and multibyte boundaries.
        canonical = model.parse_bzi_to_recipe_json(BZI_TEMPLATE)
        source = StringSubclass(BZI_TEMPLATE + "# " + "a袋😀" * 6_000 + "\n")
        size = len(source.encode("utf-8"))
        self.assertEqual(model.parse_bzi_to_recipe_json(source, budget={"max_recipe_bytes": size}), canonical)
        with self.assertRaises(BaoziLimitExceededError):
            model.parse_bzi_to_recipe_json(source, budget={"max_recipe_bytes": size - 1})

    def test_recipe_input_utf8_encoding_has_bounded_temporary_allocations(self):
        max_bytes = 1024 * 1024
        # The code points fit the admission check, but UTF-8 needs 2 MiB.
        oversized = "😀" * (max_bytes // 2)
        for entry in (model.parse_bzi_to_recipe_json, model.compile_recipe_text,
                      model.format_recipe_bzi, canonicalize_recipe_json, compile_recipe_json):
            with self.subTest(entry=entry):
                tracemalloc.start()
                try:
                    before, _ = tracemalloc.get_traced_memory()
                    tracemalloc.reset_peak()
                    with self.assertRaises(BaoziLimitExceededError) as limit:
                        entry(oversized, budget={"max_recipe_bytes": max_bytes})
                    _, peak = tracemalloc.get_traced_memory()
                finally:
                    tracemalloc.stop()
                self.assertEqual(limit.exception.code, "model.budget_exceeded")
                self.assertLess(peak - before, 512 * 1024)

        # One non-BMP character can make CPython reserve four bytes per code
        # point, even though the actual UTF-8 source fits the requested limit.
        canonical = model.parse_bzi_to_recipe_json(BZI_TEMPLATE)
        source = BZI_TEMPLATE + "# " + "a" * max_bytes + "😀\n"
        size = len(source.encode("utf-8"))
        tracemalloc.start()
        try:
            before, _ = tracemalloc.get_traced_memory()
            tracemalloc.reset_peak()
            resolved = model.parse_bzi_to_recipe_json(source, budget={"max_recipe_bytes": size})
            _, peak = tracemalloc.get_traced_memory()
        finally:
            tracemalloc.stop()
        self.assertEqual(resolved, canonical)
        self.assertLess(peak - before, size + 512 * 1024)

    def test_format_bzi_resolved_and_template_round_trips(self):
        solid = model.Solid.box((model.ParamRef("width"), model.ParamRef("height"), 0.5)).with_params(
            width=model.Param.float(1.0), height=model.Param.float(1.0),
        )
        template = solid.to_template_json()
        params = {"width": 0.75, "height": 2.0}
        canonical = model.Solid.box((0.75, 2.0, 0.5)).to_recipe_json()
        resolved = model.format_recipe_bzi(template, params=params)
        self.assertTrue(resolved.startswith("bzi 1\n"))
        self.assertNotIn("override ", resolved)
        self.assertEqual(model.parse_bzi_to_recipe_json(resolved), canonical)

        editable = model.format_recipe_bzi(template, params=params, template=True)
        self.assertIn("override width = float(0.75)", editable)
        self.assertIn("param width ", editable)
        self.assertEqual(model.parse_bzi_to_recipe_json(editable), canonical)
        self.assertEqual(model.parse_bzi_to_recipe_json(editable, params={"width": 1.25}),
                         model.Solid.box((1.25, 2.0, 0.5)).to_recipe_json())
        with self.assertRaises(BaoziLimitExceededError) as limit:
            model.format_recipe_bzi(template, params=params, template=True, budget={"max_recipe_bytes": 5})
        self.assertEqual(limit.exception.code, "model.budget_exceeded")

    def test_compile_recipe_text_overlays_params_and_matches_json_compilation(self):
        compiled = model.compile_recipe_text(BZI_TEMPLATE, params={"width": 1.25})
        bounds = compiled.scene.compute_bounds()
        self.assertEqual(tuple(hi - lo for lo, hi in zip(bounds.min, bounds.max)), (1.25, 2.0, 0.5))
        self.assertEqual(compiled.cleanup_reports, [])
        canonical = model.parse_bzi_to_recipe_json(BZI_TEMPLATE, params={"width": 1.25})
        self.assertEqual(compiled.build_key, compile_recipe_json(canonical).build_key)

        template = model.Solid.box((model.ParamRef("width"), 1, 1)).with_params(
            width=model.Param.float(1.0),
        ).to_template_json()
        kwargs = {"params": {"width": 2.0}, "engine": "exact", "validate_f32_precision": True,
                  "smooth_angle_deg": 30.0, "check_coarse_overlap": True, "embed_mating_metadata": True}
        expected = compile_recipe_json(template, **kwargs)
        for source in (template, "\ufeff \r\n" + template, "\ufeff\f  " + template, "\f " + template):
            built = model.compile_recipe_text(source, **kwargs)
            self.assertEqual((built.recipe_digest, built.build_key), (expected.recipe_digest, expected.build_key))

    def test_bzi_errors_keep_source_positions_and_limits(self):
        invalid = '\ufeff# comment\r\nbzi 1\r\nname = "袋"\r\n"袋" = box($(1m + missing), 1, 1)'
        for parse in (model.parse_bzi_to_recipe_json, model.compile_recipe_text):
            with self.subTest(parse=parse), self.assertRaisesRegex(model.BaoziModelError, "4:18:.*missing") as error:
                parse(invalid)
            self.assertIn("4:18:", error.exception.message)
            with self.assertRaises(BaoziLimitExceededError) as limit:
                parse(BZI_TEMPLATE, budget={"max_recipe_bytes": 8})
            self.assertEqual(limit.exception.code, "model.budget_exceeded")

        source = """bzi 1
param extent: float = 1.0
base = box(1,1,1) | fit_bounds {target_extent_m: $extent}
root {source: base}
"""
        with self.assertRaisesRegex(model.BaoziModelError, "3:21:.*target dimensions") as failure:
            model.compile_recipe_text(source, params={"extent": 0.0})
        self.assertEqual(failure.exception.code, "model.invalid_recipe")
        self.assertEqual(failure.exception.node, "base")
        token = CancellationToken()
        token.cancel()
        with self.assertRaises(BaoziCancelledError):
            model.compile_recipe_text(source, cancellation=token)

    def test_bzi_errors_include_nested_loop_iterations(self):
        source = """bzi 1
for i in 2..4 {
  for j in 0..2 {
    part_{i}_{j} = box($(1 / (i - j - 1)), 1, 1)
  }
}
"""
        for entry in (model.parse_bzi_to_recipe_json, model.compile_recipe_text):
            with self.subTest(entry=entry):
                with self.assertRaisesRegex(
                    model.BaoziModelError, r"4:28:.*division by zero.*loop iterations \[2, 1\]"
                ) as error:
                    entry(source)
                self.assertIn("loop iterations [2, 1]", error.exception.message)
                self.assertEqual(error.exception.code, "model.invalid_recipe")

    def test_external_cleanup_fit_and_collision_proxy(self):
        asset = load_bytes("scan.obj", b"""o patch
v 4 2 3
v 6 2 3
v 4 3 3
f 1 2 3
o sliver
v 50 0 0
v 60 0 0
v 70 0 0
f 4 5 6
""").scene
        source = """bzi 1
option up_axis = +Y
proxy = external_part("scan.obj")
    | condition_external {steps: [remove_degenerates {}, remove_degenerates {}, fix_infacing_normals {}]}
    | fit_bounds {target_extent_m: 4m}
    | collision_proxy {margin_m: 12.5cm}
root {source: proxy}
"""
        compiled = model.compile_recipe_text(source, assets={"scan.obj": asset})
        (report,) = compiled.cleanup_reports
        self.assertEqual(report["logical_ref"], "scan.obj")
        self.assertEqual(report["def_name"], "proxy.__pipe_1")
        self.assertTrue(report["adapter_tag"].startswith("baozi/model-cleanup/v1/"))
        assets = {"scan.obj": asset}
        self.assertEqual(compiled.build_key, model.compile_recipe_text(source, assets=assets).build_key)
        canonical = model.parse_bzi_to_recipe_json(source)
        self.assertEqual(compiled.build_key, compile_recipe_json(canonical, assets=assets).build_key)
        single_step = source.replace("remove_degenerates {}, remove_degenerates {}, fix_infacing_normals {}",
                                     "remove_degenerates {}")
        uncleaned_source = "\n".join(line for line in source.splitlines() if "| condition_external" not in line)
        self.assertNotEqual(compiled.build_key, model.compile_recipe_text(single_step, assets=assets).build_key)
        uncleaned = model.compile_recipe_text(uncleaned_source, assets=assets)
        self.assertEqual(uncleaned.cleanup_reports, [])
        self.assertNotEqual(compiled.build_key, uncleaned.build_key)
        removed, unchanged, skipped = report["steps"]
        self.assertEqual([(step["step_index"], step["step_name"], step["status"]) for step in report["steps"]],
                         [(0, "remove_degenerates", "applied"), (1, "remove_degenerates", "no_change"),
                          (2, "fix_infacing_normals", "skipped")])
        self.assertEqual((removed["triangles_before"], removed["triangles_after"]), (2, 1))
        self.assertEqual((removed["vertices_before"], removed["vertices_after"]), (6, 3))
        for step in (unchanged, skipped):
            self.assertEqual((step["triangles_before"], step["triangles_after"]), (1, 1))
            self.assertEqual((step["vertices_before"], step["vertices_after"]), (3, 3))
        for step in report["steps"]:
            self.assertEqual(step["dropped_diagnostics"], 0)
            self.assertIsNone(step["max_dropped_severity"])
        (empty,) = [row for row in removed["diagnostics"] if row["code"] == "remove_degenerates.empty_primitive"]
        self.assertEqual((empty["source_mesh"], empty["source_primitive"]), (1, 0))
        (warning,) = skipped["diagnostics"]
        self.assertEqual((warning["code"], warning["severity"]), ("fix_normals.skipped_open_shell", "warning"))
        self.assertTrue(warning["message"])
        self.assertEqual(warning["source_mesh"], 0)
        self.assertIsNone(warning["source_primitive"])
        report["steps"].clear()
        self.assertEqual(len(compiled.cleanup_reports[0]["steps"]), 3)
        self.assertEqual(asset.quality().triangle_count, 2)
        bounds = compiled.scene.compute_bounds()
        self.assertEqual(tuple(bounds.min), (-2.125, -0.125, -0.125))
        self.assertEqual(tuple(bounds.max), (2.125, 2.125, 0.125))
        quality = compiled.scene.quality()
        self.assertTrue(quality.is_watertight)
        self.assertEqual(quality.triangle_count, 12)

        proxy = (model.Solid.external_part("scan.obj")
                 .condition_external([{"step": "remove_degenerates"}])
                 .fit_bounds(fit_box_m=(4, model.ParamRef("height"), 4))
                 .collision_proxy(margin_m=0.125)
                 .with_params(height=model.Param.float(2)))
        from_builder = proxy.compile(assets={"scan.obj": asset})
        self.assertEqual(from_builder.cleanup_reports[0]["steps"], [removed])
        self.assertEqual(tuple(from_builder.scene.compute_bounds().max), tuple(bounds.max))
        with self.assertRaises(BaoziLimitExceededError) as limit:
            proxy.compile(assets={"scan.obj": asset}, budget={"max_nodes": 4})
        self.assertEqual(limit.exception.code, "model.budget_exceeded")

    def test_painted_boolean_exports_both_leaf_materials(self):
        body = model.Solid.chamfered_box((4, 2, 3), 0.2).paint(
            model.Material(base_color=(1, 0, 0, 1)), name="body"
        )
        cutter = model.Solid.box((1, 2, 1)).translate(0, 0.5, 0).paint(
            model.Material(base_color=(0, 0, 1, 1)), name="cavity"
        )
        assembly = model.Assembly("Housing").add(body - cutter, name="shell", ground=True)
        recipe = assembly.to_recipe_json()
        built = assembly.compile()
        self.assertEqual(built.recipe_digest, hashlib.sha256(recipe.encode()).hexdigest())
        self.assertEqual(built.stats["csg_ops"], 1)
        self.assertGreater(built.stats["boolean_seam_edge_count"], 0)
        self.assertIsInstance(built.scene, Scene)
        built.scene.validate()
        encoded = built.scene.export_bytes("glb")
        self.assertEqual(encoded.format, "glb")
        self.assertTrue(encoded.bytes.startswith(b"glTF"))
        readback = load_bytes("housing.glb", encoded.bytes).scene
        used_materials = {
            readback.materials[primitive.material].name
            for mesh in readback.meshes
            for primitive in mesh.primitives
            if primitive.material is not None
        }
        self.assertEqual(used_materials, {"body", "cavity"})
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "housing.glb"
            built.scene.export_file(path)
            self.assertTrue(path.read_bytes().startswith(b"glTF"))

    def test_shared_definitions_are_explicit_and_deterministic(self):
        size = [2, 3, 4]
        shared = model.Solid.box(size)
        size[0] = 100
        assembly = model.Assembly().add(shared, name="original")
        pair = assembly.add(shared.mirror("yz"), translate=(5, 0, 0))
        recipe = json.loads(pair.to_recipe_json())
        original, mirrored = [root["source"] for root in recipe["roots"]]
        self.assertEqual(recipe["defs"][original], {"op": "box", "size": [2, 3, 4]})
        self.assertEqual(recipe["defs"][mirrored], {"op": "mirror", "axis": "x", "source": original})
        self.assertEqual(len(json.loads(assembly.to_recipe_json())["roots"]), 1)
        self.assertEqual(pair.to_recipe_json(), pair.to_recipe_json())
        self.assertEqual(pair.digest(), pair.compile().recipe_digest)
        self.assertEqual(pair.digest(), pair.digest())
        overlap = assembly.add(shared, name="overlap").compile(check_coarse_overlap=True)
        self.assertEqual(overlap.diagnostics[0].severity, "warning")
        self.assertEqual(overlap.diagnostics[0].code, "coarse_aabb_overlap")
        with self.assertRaises(FrozenInstanceError):
            pair.name = "changed"

    def test_external_assets_are_explicit_and_affect_build_keys(self):
        ornament = model.Solid.external_part("ornament")
        scene = load_bytes("ornament.obj", b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").scene
        built = ornament.compile(assets={"ornament": scene})
        built.scene.validate()
        self.assertEqual(built.stats["mesh_count"], 1)
        self.assertEqual(built.build_key, ornament.compile(assets={"ornament": scene}).build_key)
        other = model.Solid.box((1, 1, 1)).compile().scene
        self.assertNotEqual(built.build_key, ornament.compile(assets={"ornament": other}).build_key)
        model.Solid.external_solid("ornament", material=model.Material()).compile(
            assets={"ornament": other}
        ).scene.validate()
        with self.assertRaises(model.BaoziModelError) as invalid:
            ornament.compile(assets={"other": scene})
        self.assertEqual(invalid.exception.code, "model.external_asset_error")
        self.assertIn("ornament", invalid.exception.message)
        self.assertIsNotNone(invalid.exception.node)

    def test_budget_and_cancellation_use_structured_errors(self):
        solid = model.Solid.box((1, 1, 1))
        with self.assertRaises(BaoziLimitExceededError) as limited:
            solid.array_linear(100, (2, 0, 0)).compile(budget={"max_instances": 4})
        self.assertEqual(limited.exception.code, "model.budget_exceeded")
        with self.assertRaises(BaoziLimitExceededError):
            solid.array_radial(10**9, rotate_items=False).compile(budget={"max_instances": 4})
        token = CancellationToken()
        token.cancel()
        with self.assertRaises(BaoziCancelledError) as cancelled:
            solid.compile(cancellation=token)
        self.assertEqual(cancelled.exception.code, "model.cancelled")

    def test_fixed_radial_arrays_share_the_encoding_budget(self):
        solid = model.Solid.box((1, 1, 1))
        first = solid.array_radial(3, radius=2, rotate_items=False)
        second = solid.array_radial(3, radius=4, rotate_items=False)
        assembly = model.Assembly().add(first).add(second)
        with self.assertRaises(BaoziLimitExceededError) as limited:
            assembly._recipe_json({"max_instances": 5})
        self.assertEqual(limited.exception.code, "model.budget_exceeded")
        self.assertIn("instances", limited.exception.message)
        with self.assertRaises(BaoziLimitExceededError):
            assembly.compile(budget={"max_instances": 5})
        with self.assertRaises(BaoziLimitExceededError) as limited:
            assembly._recipe_json({"max_nodes": 10})
        self.assertIn("nodes", limited.exception.message)
        assembly._recipe_json({"max_nodes": 11, "max_instances": 8})
        assembly.compile(budget={"max_nodes": 11, "max_instances": 16})

        duplicate = solid.array_radial(3, radius=2, rotate_items=False)
        shared = model.Assembly().add(first).add(duplicate)
        encoded = json.loads(shared._recipe_json({"max_nodes": 7, "max_instances": 5}))
        self.assertEqual(encoded["roots"][0]["source"], encoded["roots"][1]["source"])

    def test_recipe_encoder_checks_the_serialized_byte_count(self):
        assembly = model.Assembly(name="é").add(model.Solid.box((1, 1, 1)))
        encoded = assembly._recipe_json()
        length = len(encoded.encode("utf-8"))
        self.assertEqual(assembly._recipe_json({"max_recipe_bytes": length}), encoded)
        with self.assertRaises(BaoziLimitExceededError) as limited:
            assembly._recipe_json({"max_recipe_bytes": length - 1})
        self.assertIn("recipe bytes", limited.exception.message)

    def test_profiles_selectors_sockets_and_animation(self):
        profile = model.Profile2D.rect(4, 3)
        beveled = profile.chamfer_corner(0, 0.2).fillet_corner(2, 0.2)
        selector = model.FaceSelector.facing((0, 1, 0)) & ~model.FaceSelector.tag("hidden")
        solid = model.Solid.extrude(beveled, 2).tag("top", selector).paint(
            model.Material(), model.FaceSelector.tag("top") | model.FaceSelector.area_gt(30)
        )
        solid = solid.with_socket("cap", (0, 1, 0)).translate(2, 0, 0).with_socket("side", (2, 0, 0))
        assembly = model.Assembly().add(solid, name="base").add_animation(
            "base", "raise", "translation", [(0, (2, 0, 0)), (1, (2, 1, 0))]
        )
        built = assembly.compile()
        self.assertEqual(built.sockets["base/cap"]["origin"], [2, 1, 0])
        self.assertEqual(built.sockets["base/side"]["origin"], [4, 0, 0])
        self.assertEqual(built.scene.animations[0].name, "raise")
        self.assertEqual(len(profile.outer), 4)
        self.assertGreater(len(beveled.outer), 4)

    def test_placement_offsets_and_radial_item_orientation(self):
        base = model.Solid.box((2, 2, 2))
        top = model.Solid.box((1, 1, 1))
        placed = base.place_on_top(top, offset=(0, 0.5, 0)).compile().scene.compute_bounds()
        self.assertEqual(placed.min, (-1.0, -1.0, -1.0))
        self.assertEqual(placed.max, (1.0, 2.5, 1.0))
        with self.assertRaises(ValueError):
            base.place_on_top(top, offset=(3, 0.5, -2))
        with_socket = top.with_socket("tip", (0.5, 0, 0))
        fixed = with_socket.array_radial(4, radius=2, rotate_items=False).compile()
        rotating = with_socket.array_radial(4, radius=2).compile()
        self.assertEqual(len(fixed.sockets), 4)
        for socket in fixed.sockets.values():
            self.assertEqual(socket["forward"], [0, 0, 1])
        self.assertTrue(any(socket["forward"][0] > 0.9 for socket in rotating.sockets.values()))
        attached = base.attach("top_center", with_socket, "tip").compile()
        self.assertIn([0, 1, 0], [socket["origin"] for socket in attached.sockets.values()])

    def test_nested_assembly_and_full_spin_move_the_blade_in_each_quadrant(self):
        base = model.Solid.box((2, 1, 2))
        hub = model.Solid.box((1, 1, 1))
        blade = model.Solid.box((4, .25, .25))
        rooted = model.Assembly().add(base, name="base", ground=True)
        assembly = (rooted.add(hub, name="hub", parent="base", attach=model.Attach.on_top(.002))
                    .add(blade, name="blade", parent="hub", attach=model.Attach.socket("max_x", "min_x", .002))
                    .add_spin("hub", "spin"))
        roots = json.loads(assembly.to_template_json())["roots"]
        self.assertEqual(len(roots), 1)
        self.assertNotIn("attach", roots[0])
        self.assertNotIn("children", json.loads(rooted.to_template_json())["roots"][0])
        hub_wire, = roots[0]["children"]
        blade_wire, = hub_wire["children"]
        self.assertEqual((roots[0]["name"], hub_wire["name"], blade_wire["name"]), ("base", "hub", "blade"))
        self.assertEqual(hub_wire["attach"], {"kind": "on_top", "gap": .002})
        self.assertEqual(blade_wire["attach"], {"kind": "socket", "parent_socket": {"anchor": "max_x"},
                                               "child_socket": {"anchor": "min_x"}, "gap": .002})
        self.assertEqual(json.loads(assembly.to_recipe_json())["motions"][0]["target"], "hub")
        built = assembly.compile()
        self.assertEqual([clip.name for clip in built.scene.animations], ["spin"])
        self.assertEqual(len(built.mating_relations), 2)
        nodes = built.scene.nodes
        named = {node.name: node for node in nodes}
        self.assertEqual(nodes[named["hub"].parent].parent, named["base"].id)
        ancestor = nodes[named["blade"].parent]
        while ancestor.parent is not None and ancestor.id != named["hub"].id:
            ancestor = nodes[ancestor.parent]
        self.assertEqual(ancestor.id, named["hub"].id)
        for time, field, axis, expected in [
            (0, "bounds_max_meters", 0, 4.502),
            (.25, "bounds_min_meters", 2, -4.502),
            (.5, "bounds_min_meters", 0, -4.502),
            (.75, "bounds_max_meters", 2, 4.502),
            (1, "bounds_max_meters", 0, 4.502),
        ]:
            with self.subTest(time=time):
                audited = built.audit(pose_at=time, clip="spin")
                self.assertEqual((audited.clip_name, audited.clip_index, audited.pose_at), ("spin", 0, time))
                self.assertAlmostEqual(getattr(audited.metrics, field)[axis], expected, places=5)
        with self.assertRaisesRegex(ValueError, "attach requires a parent"):
            rooted.add(hub, attach=model.Attach.on_top())
        with self.assertRaisesRegex(ValueError, "cannot be combined with ground"):
            rooted.add(hub, parent="base", attach=model.Attach.on_top(), ground=True)
        with self.assertRaisesRegex(ValueError, "unknown parent"):
            rooted.add(hub, parent="hub")
        with self.assertRaisesRegex(ValueError, "ambiguous parent"):
            rooted.add(base, name="base").add(hub, parent="base")
        for budget in ({"max_instances": 2}, {"max_depth": 2}, {"max_procedural_keyframes": 8}):
            with self.subTest(budget=budget), self.assertRaises(BaoziLimitExceededError):
                assembly.compile(budget=budget)

    def test_parameterized_socket_selections_have_an_explicit_kind(self):
        base = model.Solid.box((2, 1, 2)).with_socket("top_center", (.5, .5, 0))
        pin = model.Solid.box((.5, .5, .5))
        ref = model.SocketRef
        root = model.Assembly(params={"socket": model.Param.str("top_center")}).add(base, name="base")
        anchor = model.Attach.socket(ref.anchor(model.ParamRef("socket")), "bottom_center")
        named = model.Attach.socket(ref.named(model.ParamRef("socket")), "bottom_center")
        for attachment, literal, expected in [
            (anchor, model.Attach.socket("top_center", "bottom_center"), (0, .5, 0)),
            (named, model.Attach.socket("named:top_center", "bottom_center"), (.5, .5, 0)),
        ]:
            param = root.add(pin, name="pin", parent="base", attach=attachment)
            plain = root.add(pin, name="pin", parent="base", attach=literal)
            self.assertEqual(param.to_recipe_json(), plain.to_recipe_json())
            self.assertEqual(param.compile().mating_relations[0].plane_point_local, expected)
        with self.assertRaisesRegex(TypeError, "SocketRef"):
            model.Attach.socket(model.ParamRef("socket"), "bottom_center")
        with self.assertRaisesRegex(TypeError, "literal"):
            root.add(pin, parent=model.ParamRef("socket"))
        templated_root = model.Assembly(params={"parent": model.Param.str("base")}).add(
            base, name=model.ParamRef("parent"))
        with self.assertRaisesRegex(ValueError, "unknown parent"):
            templated_root.add(pin, parent="base")

    def test_skeleton_weight_strategies_and_named_rotation_tracks(self):
        body = model.Solid.box((2, 2, 2)).tag("top", model.FaceSelector.facing((0, 1, 0)))
        joints = [model.Joint("tip", "root", translate=(0, 1, 0)), model.Joint("root")]
        skeleton = model.Skeleton(joints)
        joints.clear()
        for weights in (
            model.SkinBind.rigid("rig", "tip"),
            model.SkinBind.axis_gradient("rig", (0, 1, 0), [(-1, "root"), (1, "tip")], smoothstep=True),
            model.SkinBind.bone_proximity("rig"),
            model.SkinBind.by_face_tag("rig", {"top": "tip"}, "root"),
        ):
            assembly = (model.Assembly().add_skeleton("rig", skeleton).add(body, name="skin", skin=weights)
                        .add_axis_angle_animation("skin/tip", "axis", (0, 0, 1), [(0, 0), (1, 360)])
                        .add_euler_animation("skin/root", "euler", [(0, (0, 0, 0)), (1, (0, 0, 90))], order="zyx")
                        .add_oscillate("skin/tip", "swing", channel="translate", axis=(1, 0, 0), amplitude=.25)
                        .add_orbit("skin", "orbit", center=(-2, 0, 0), angle_deg=90, orient_to_tangent=True))
            recipe = json.loads(assembly.to_recipe_json())
            self.assertEqual(recipe["skeletons"]["rig"]["joints"][0]["parent"], "root")
            self.assertEqual(recipe["roots"][0]["skin"]["skeleton"], "rig")
            self.assertEqual(recipe["animations"][0]["target"], "skin/tip")
            self.assertEqual(recipe["animations"][0]["values"]["axis_angle_deg"]["angles_deg"], [0, 360])
            self.assertEqual(recipe["animations"][1]["values"]["euler_deg"]["order"], "zyx")
            self.assertEqual(recipe["motions"][0]["channel"], {"kind": "translate", "axis": [1, 0, 0]})
            self.assertEqual(recipe["motions"][1]["target"], "skin")
            built = assembly.compile()
            built.scene.validate()
            self.assertEqual({clip.name: clip.channel_count for clip in built.scene.animations},
                             {"axis": 1, "euler": 1, "swing": 1, "orbit": 2})
            self.assertIsNotNone(built.audit(pose_at=.25, clip="swing").metrics.bounds_max_meters)

    def test_crease_subdivision_and_procedural_texture_table(self):
        box = model.Solid.box((2, 2, 2))
        rule = model.CreaseRule(model.EdgeSelector.all(), 2, assertion=12)
        solid = box.subdivide(1, creases=(rule,))
        dark, light = (.1, .2, .3, 1), (.8, .9, 1, 1)
        tex = model.Texture
        definitions = {
            "checker": tex.checker(8, 8, dark, light, (2, 2)),
            "stripes": tex.stripes(8, 8, dark, light, 4, axis="v"),
            "grid": tex.grid(8, 8, dark, light, (3, 2), .125),
            "gradient": tex.gradient(8, 8, dark, light, axis="v"),
            "brush": tex.brushed_metal(8, 8, dark, light, 4, seed=2**64-1),
            "brick": tex.brick(8, 8, dark, light, (2, 2), .125),
            "orm": tex.metallic_roughness(8, 8, .5, .4, .3),
            "normals": tex.normal_map(8, 8, model.ScalarPattern.brushed_metal(4, seed=2**64-1)),
        }
        material = model.Material(base_color_texture="checker", metallic_roughness_texture="orm",
                                  normal_texture="normals", occlusion_texture="orm", occlusion_strength=.6,
                                  emissive_texture="gradient", emissive=(.25, .25, .25), emissive_strength=2,
                                  transmission=.3, clearcoat=.5, alpha_mode=model.AlphaMode.mask())
        assembly = model.Assembly().add(solid, material=material)
        for name, texture in definitions.items():
            assembly = assembly.add_texture(name, texture)
        wire = json.loads(assembly.to_recipe_json())
        subdiv = next(value for value in wire["defs"].values() if value["op"] == "subdivide")
        self.assertEqual(subdiv["creases"], [{"selector": "all", "weight": 2, "assertion": {"exact_count": 12}}])
        self.assertEqual(wire["textures"]["brush"]["seed"], 2**64-1)
        self.assertEqual(wire["textures"]["normals"]["height_source"]["kind"], "brushed_metal")
        built = assembly.compile()
        self.assertEqual(built.scene.quality().triangle_count, 48)
        self.assertEqual(built.scene.compute_bounds().max, (1, 1, 1))
        self.assertEqual(box.subdivide(1, scheme="loop").compile().scene.quality().triangle_count, 48)
        with self.assertRaises(model.BaoziModelError) as mismatch:
            box.subdivide(1, creases=(model.CreaseRule(model.EdgeSelector.all(), 1, assertion=11),)).compile()
        self.assertEqual(mismatch.exception.code, "model.selector_mismatch")
        self.assertEqual(set(wire["textures"]), set(definitions))
        images = {image.name: image for image in built.audit(target="web").images}
        self.assertEqual(set(images), {"checker", "orm", "normals", "gradient"})
        self.assertEqual((images["checker"].width, images["checker"].height, images["checker"].format), (8, 8, "png"))
        self.assertEqual(images["orm"].usages, ("metallic_roughness", "occlusion"))
        for budget in ({"max_textures": 7}, {"max_texture_dimension": 7}, {"max_total_texture_bytes": 1}):
            with self.subTest(budget=budget), self.assertRaises(BaoziLimitExceededError):
                assembly.compile(budget=budget)

    def test_contact_audit_uses_compiled_explicit_or_embedded_exemptions(self):
        base = model.Solid.box((2, 1, 2))
        # The declared patch covers the full common face, including nearby points.
        hub = model.Solid.box((2, .5, 2))
        assembly = (model.Assembly().add(base, name="base", ground=True)
                    .add(hub, name="hub", parent="base", attach=model.Attach.on_top(.002))
                    .add_animation("hub", "dip", "translation", [(0, (0, 0, 0)), (.5, (0, -.125, 0)), (1, (0, 0, 0))])
                    .add_animation("hub", "0", "translation", [(0, (0, 0, 0)), (1, (0, 0, 0))]))
        built = assembly.compile()
        embedded = assembly.compile(embed_mating_metadata=True)
        self.assertEqual(built.recipe_digest, embedded.recipe_digest)
        self.assertNotEqual(built.build_key, embedded.build_key)
        self.assertIsNone(built.audit().contacts)
        relation, = built.mating_relations
        self.assertIsInstance(relation, ContactMatingExemption)
        self.assertEqual(relation.expected_gap_meters, .002)
        self.assertEqual(relation.plane_normal_local, (0, 1, 0))
        self.assertIsInstance(relation.target_leaf_nodes, tuple)
        with self.assertRaises(AttributeError):
            relation.expected_gap_meters = 1
        def explicit(**changes):
            fields = {key: getattr(relation, key) for key in (
                "target_leaf_nodes", "child_leaf_nodes", "reference_node", "plane_point_local", "plane_normal_local",
                "u_axis_local", "v_axis_local", "footprint_min_uv", "footprint_max_uv", "expected_gap_meters",
            )}
            return ContactMatingExemption(**{**fields, **changes})

        for field in ["target_leaf_nodes", "child_leaf_nodes"]:
            with self.assertRaises(BaoziLimitExceededError):
                explicit(**{field: repeat(1)})
            self.assertEqual(getattr(explicit(**{field: iter([1, 2])}), field), (1, 2))
        self.assertEqual(explicit(label="雪").label, "雪")
        rest = built.audit(check_contacts=True, warn_on_near_gap=True)
        self.assertIsInstance(rest, AuditReport)
        self.assertFalse(rest.has_errors)
        self.assertEqual(rest.contacts.status_counts.near_gap, 1)
        self.assertEqual(rest.contacts.non_exempted_near_gaps, 0)
        pair, = rest.contacts.pairs
        self.assertEqual(pair.classification, "near_gap")
        self.assertTrue(pair.exempted_mating)
        self.assertAlmostEqual(pair.min_surface_distance_m, .002, places=6)
        self.assertIn(rest.contacts.bodies[pair.body_b].node, relation.child_leaf_nodes)
        with self.assertRaises(AttributeError):
            pair.classification = "disjoint"

        unexempted = built.scene.audit(check_contacts=True, warn_on_near_gap=True)
        self.assertFalse(unexempted.contacts.pairs[0].exempted_mating)
        self.assertIn(("contact.near_gap", "warning"), {(row.code, row.severity) for row in unexempted.findings})
        authored = built.scene.audit(check_contacts=True, mating_exemptions=(explicit(),))
        self.assertTrue(authored.contacts.pairs[0].exempted_mating)
        invalid = built.scene.audit(check_contacts=True, mating_exemptions=[explicit(reference_node=2**32-1)])
        self.assertEqual(invalid.contacts.diagnostics.invalid_mating_exemptions, 1)
        self.assertFalse(invalid.contacts.pairs[0].exempted_mating)
        outside = built.audit(check_contacts=True, near_gap=.001)
        self.assertEqual(outside.contacts.status_counts.disjoint, 1)

        exported = embedded.scene.export_bytes("glb")
        scene = load_bytes("assembly.glb", exported.bytes).scene
        self.assertTrue(scene.audit(check_contacts=True).contacts.pairs[0].exempted_mating)
        self.assertFalse(scene.audit(check_contacts=True, mating_exemptions=[]).contacts.pairs[0].exempted_mating)
        for audited in (built.audit(pose_at=.5, clip=0, check_contacts=True),
                        scene.audit(pose_at=.5, clip="dip", check_contacts=True)):
            self.assertEqual(audited.clip_name, "dip")
            self.assertTrue(audited.has_errors)
            self.assertEqual(audited.contacts.status_counts.intersecting, 1)
            self.assertFalse(audited.contacts.pairs[0].exempted_mating)
            self.assertIn("contact.intersecting", {row.code for row in audited.findings})
            self.assertLess(audited.metrics.bounds_max_meters[1], rest.metrics.bounds_max_meters[1])
        self.assertFalse(built.audit(pose_at=.5, clip="0", check_contacts=True).has_errors)
        with self.assertRaises(BaoziEvalError) as missing:
            built.audit(pose_at=.5, clip="missing")
        self.assertEqual(missing.exception.code, "eval.clip_not_found")
        with self.assertRaisesRegex(ValueError, "clip requires pose_at"):
            built.audit(clip=0)
        token = CancellationToken()
        token.cancel()
        for snapshot in (built, scene):
            with self.assertRaises(BaoziCancelledError) as cancelled:
                snapshot.audit(pose_at=.5, check_contacts=True, cancellation=token)
            self.assertEqual(cancelled.exception.code, "eval.cancelled")
            for options in ({"near_gap": float("nan")}, {"contact_tolerance": float("inf")},
                            {"near_gap": -1.0}, {"contact_tolerance": -.001},
                            {"contact_tolerance": .002, "near_gap": .001}):
                for enabled in (False, True):
                    with self.subTest(options=options, enabled=enabled), self.assertRaises(BaoziEvalError):
                        snapshot.audit(check_contacts=enabled, **options)

        class UnreadableRelations(list):
            def __iter__(self):
                raise AssertionError("cancelled audit must not iterate exemptions")

        with self.assertRaises(BaoziCancelledError) as cancelled:
            scene.audit(check_contacts=True, mating_exemptions=UnreadableRelations([relation]), cancellation=token)
        self.assertEqual(cancelled.exception.code, "eval.cancelled")


if __name__ == "__main__":
    unittest.main()
