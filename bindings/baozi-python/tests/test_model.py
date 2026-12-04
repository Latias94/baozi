"""Exercise the modeling API through the native extension."""

import hashlib
import json
import tempfile
import unittest
from dataclasses import FrozenInstanceError
from pathlib import Path

from baozi3d import BaoziCancelledError, BaoziLimitExceededError, CancellationToken, Scene, load_bytes
from baozi3d import model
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
