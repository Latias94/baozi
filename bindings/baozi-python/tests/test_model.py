"""Exercise the modeling API through the native extension."""

import copy
import hashlib
import json
import pickle
import struct
import tempfile
import unittest
from collections import UserDict
from dataclasses import FrozenInstanceError
from pathlib import Path
from types import MappingProxyType

from baozi3d import BaoziCancelledError, BaoziLimitExceededError, CancellationToken, Scene, load_bytes
from baozi3d import _baozi3d, model
from baozi3d._baozi3d import canonicalize_recipe_json, compile_recipe_json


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


if __name__ == "__main__":
    unittest.main()
