"""Exercise declarative paths, surface maps, and inspection through native builds."""

import json
import struct

import pytest

from baozi3d import BaoziCancelledError, BaoziLimitExceededError, CancellationToken, model


@pytest.mark.parametrize("kind, spans", [("arc", 1), ("cubic_bezier", 1), ("catmull_rom", 2)])
def test_declarative_paths_sample_with_resolved_parameters_and_build_limits(kind, spans):
    count = model.ParamRef("count")
    end = model.ParamRef("end")
    twist = model.ParamRef("twist")
    if kind == "arc":
        path = model.PathSpec.arc((0, 0, 0), end, (0, 1, 0), (1, 0, 0), 90, count,
                                  up_hint=(0, 1, 0), twist_deg=twist)
    elif kind == "cubic_bezier":
        path = model.PathSpec.cubic_bezier((0, 0, 0), (0, 1, 0), (0, 2, 0), (0, end, 0), count,
                                           up_hint=(1, 0, 0), twist_deg=twist)
    else:
        path = model.PathSpec.catmull_rom([(0, 0, 0), (0, 1, 0), (0, end, 0)], False, count,
                                          up_hint=(1, 0, 0), twist_deg=twist)
    solid = model.Solid.sweep(model.Profile2D.rect(0.2, 0.2), path).with_params(
        count=model.Param.int(4), end=model.Param.float(3.0), twist=model.Param.float(5.0),
    )
    params = {"count": 8, "end": 2.5}
    wire = json.loads(solid.to_template_json())["defs"]["def_0"]["path"]
    assert wire["kind"] == kind
    assert wire["twist_deg"] == {"$param": "twist"}
    segments = spans * params["count"]
    with pytest.raises(BaoziLimitExceededError, match="segments"):
        solid.compile(params=params, budget={"max_segments": segments - 1})
    built = solid.compile(params=params, budget={"max_segments": segments})
    quality = built.scene.quality()
    assert quality.is_watertight
    assert quality.triangle_count == 8 * segments + 4


def test_sweep_scale_knots_insert_the_middle_station_and_preserve_legacy_wire():
    profile = model.Profile2D.rect(1, 1)
    path = model.Path3D.polyline([(0, 0, 0), (0, 4, 0)], up_hint=(1, 0, 0))
    legacy = json.loads(model.Solid.sweep(profile, path, scale_end=1).to_template_json())["defs"]["def_0"]
    assert set(legacy["path"]) == {"points", "closed", "up_hint", "twist_deg"}
    assert "profile_scale_curve" not in legacy

    curve = [(0, 1), (0.5, model.ParamRef("bulge") + 1), (1, 1)]
    solid = model.Solid.sweep(profile, path, profile_scale_curve=curve).with_params(bulge=model.Param.float(1))
    scene = solid.compile().scene
    assert scene.quality().triangle_count == 20
    stations = {}
    for primitive in scene.meshes[0].primitives:
        for x, y, z in primitive.positions():
            stations.setdefault(float(y), set()).add((abs(float(x)), abs(float(z))))
    assert stations == {0.0: {(0.5, 0.5)}, 2.0: {(1.0, 1.0)}, 4.0: {(0.5, 0.5)}}
    with pytest.raises(model.BaoziModelError, match="mutually exclusive"):
        model.Solid.sweep(profile, path, scale_end=1, profile_scale_curve=[(0, 1), (1, 1)]).compile()


def test_surface_modifiers_preserve_geometry_and_render_the_decal_over_baked_orm():
    paint = model.Material(base_color=(0.03, 0.1, 0.8, 1), metallic=0, roughness=0.8)
    panel = model.Solid.box((2, 1, 2)).paint(paint, name="paint").with_socket("pin", (0, 0.5, 0))
    atlas = panel.auto_uv(resolution=64, gutter_px=2)
    unwrapped = model.Assembly().add(atlas, name="panel").compile()
    assert unwrapped.scene.quality().is_watertight
    assert unwrapped.sockets["panel/pin"]["origin"] == [0.0, 0.5, 0.0]
    for primitive in unwrapped.scene.meshes[0].primitives:
        uv = primitive.texcoords()
        assert uv is not None
        assert uv.min() >= 2 / 64 and uv.max() <= 1 - 2 / 64

    baked = atlas.bake_surface_maps(
        resolution=64, gutter_px=2,
        edge_wear=model.EdgeWearSpec(wear_color=(0.8, 0.8, 0.8), wear_roughness=0.2, wear_metallic=1,
                                     dihedral_threshold_deg=30, wear_width_m=0.2, intensity=1),
        cavity_ao=model.CavityAoSpec(ao_darkening=0.2, ao_roughness_boost=0.1, ray_samples=4, max_distance_m=0.65),
        micro_roughness_noise=model.RoughnessNoiseSpec(scale=4, octaves=2, persistence_bp=500, seed=7, amplitude=0.05),
    )
    projection = model.DecalProjection.planar((0, 0.5, 0), (1, 0, 0), (0, 0, -1), 1.6, 1.6, 0.05)
    stripes = model.DecalPattern.caution_stripes((1, 0, 0, 1), (1, 0.8, 0, 1), 4, 30)
    labeled = baked.project_decal(projection, stripes, face_selector=model.FaceSelector.top(),
                                  resolution=64, gutter_px=2)
    finished = model.Assembly().add(labeled, name="panel").compile()
    finished.scene.validate()
    assert finished.scene.quality().triangle_count == unwrapped.scene.quality().triangle_count
    assert finished.sockets == unwrapped.sockets
    assert any(image.usages == ("metallic_roughness", "occlusion") and (image.width, image.height) == (64, 64)
               for image in finished.audit(target="web").images)
    options = {"mode": "shaded", "orbit": (0, 90), "width": 160, "height": 120, "show_overlay": False}
    assert finished.preview(**options) != model.Assembly().add(baked, name="panel").compile().preview(**options)


def test_cylindrical_decal_applies_a_dial_to_the_selected_side_faces():
    blue = (0, 0, 1, 1)
    knob = model.Solid.cylinder(1, 2, segments=9).paint(model.Material(base_color=blue))
    wrap = model.DecalProjection.cylindrical((0, 0, 0), (0, 1, 0), (-1, 0, 0), 72, 2, 0.9, 1.1)
    dial = model.DecalPattern.radial_dial(8, 2, (1, 0, 0, 1), 0.19, 0.45)
    built = knob.project_decal(wrap, dial, face_selector=model.FaceSelector.sides(), resolution=128).compile()
    scene = built.scene
    colors = {scene.materials[p.material].base_color for p in scene.meshes[0].primitives if p.material is not None}
    assert colors == {blue, (1, 1, 1, 1)}
    assert any(image.usages == ("base_color",) and image.width == 128 for image in built.audit(target="web").images)


def test_procedural_color_and_normal_builders_generate_images_with_exact_uint_seed():
    seed = model.ParamRef("seed")
    dark, light = (0.05, 0.1, 0.2, 1), (0.6, 0.7, 0.8, 1)
    texture, height = model.Texture, model.ScalarPattern
    assembly = (model.Assembly(params={"seed": model.Param.uint(7)})
                .add_texture("grain", texture.perlin_fbm(13, 17, dark, light, 4, 3, 500, seed=seed))
                .add_texture("cells", texture.worley_cells(13, 17, dark, light, 5, 700, seed=seed))
                .add_texture("relief", texture.normal_map(13, 17, height.perlin_fbm(4, 3, 500, seed=seed)))
                .add_texture("pits", texture.normal_map(13, 17, height.worley(5, 700, seed=seed)))
                .add_texture("grip", texture.normal_map(13, 17, height.diamond_knurl(6, 8, 600))))
    box = model.Solid.box((1, 1, 1))
    for index, (color, normal) in enumerate([("grain", "relief"), ("cells", "pits"), ("grain", "grip")]):
        assembly = assembly.add(box, translate=(2 * index, 0, 0),
                                material=model.Material(base_color_texture=color, normal_texture=normal))
    params = {"seed": 2**64 - 1}
    wire = json.loads(assembly.to_recipe_json(params=params))["textures"]
    assert wire["grain"]["seed"] == wire["cells"]["seed"] == params["seed"]
    assert wire["relief"]["height_source"]["seed"] == wire["pits"]["height_source"]["seed"] == params["seed"]
    images = {image.name: image for image in assembly.compile(params=params).audit(target="web").images}
    assert set(images) == {"grain", "cells", "relief", "pits", "grip"}
    for name, image in images.items():
        assert (image.width, image.height, image.format) == (13, 17, "png")
        assert image.usages == (("base_color",) if name in ("grain", "cells") else ("normal",))


def test_preview_inspection_changes_the_render_on_both_entry_points():
    housing = model.Solid.box((2, 1.4, 1.6)).paint(model.Material(base_color=(0.1, 0.3, 0.8, 1)))
    screw = model.Solid.box((0.5, 0.3, 0.4)).paint(model.Material(base_color=(0.8, 0.2, 0.1, 1)))
    built = model.Assembly().add(housing, name="housing").add(screw, name="screw").compile()
    options = {"mode": "shaded", "width": 240, "height": 180, "show_overlay": False}
    assert built.preview(**options) == built.preview(studio_ibl=False, **options)
    orbit = (30, 20)
    orbited = built.preview(orbit=orbit, **options)
    assert orbited != built.preview(orbit=(-30, 20), **options)
    assert orbited != built.preview(orbit=orbit, studio_ibl=True, **options)
    focused = built.preview(orbit=orbit, focus_part="screw", **options)
    assert focused != orbited
    assert focused == built.preview(orbit=orbit, focus_part="screw", ghost_alpha=0.18, **options)
    assert focused != built.preview(orbit=orbit, focus_part="screw", ghost_alpha=0.65, **options)
    section = {"orbit": orbit, "focus_part": "screw", "ghost_alpha": 0.65, "studio_ibl": True,
               "clip_plane": ([0, 0, 2], 0.1)}
    png = built.preview(**section, **options)
    assert png == built.scene.preview(**section, **options)
    assert png != built.preview(**{**section, "clip_plane": None}, **options)
    assert png.startswith(b"\x89PNG\r\n\x1a\n")
    assert struct.unpack_from(">II", png, 16) == (240, 180)

    token = CancellationToken()
    token.cancel()
    with pytest.raises(BaoziCancelledError):
        built.preview(**section, **options, cancellation=token)


@pytest.mark.parametrize("options, message", [
    ({"orbit": (181, 0)}, "orbit"),
    ({"focus_part": "missing"}, "visible occurrence"),
    ({"ghost_alpha": -1e-50}, "ghost_alpha"),
    ({"ghost_alpha": 1.00000001}, "ghost_alpha"),
    ({"clip_plane": ((0, 0, 0), 0)}, "clip plane"),
])
def test_preview_reports_invalid_inspection_options(options, message):
    built = model.Solid.box((1, 1, 1)).compile()
    for target in (built, built.scene):
        with pytest.raises(ValueError, match=message):
            target.preview(width=160, height=120, **options)
