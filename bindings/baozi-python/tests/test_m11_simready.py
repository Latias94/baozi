"""Exercise articulated poses, sampled clearance, and robotics export through Python."""

from math import pi
from pathlib import Path
from xml.etree import ElementTree

import pytest

from baozi3d import BaoziCancelledError, CancellationToken, KinematicSweepReport, load_bytes, load_file, model


ARM = """bzi 1
param travel: length = 250mm
stock = box(1m, 1m, 1m)
hull = collision_proxy(stock, convex_hull(8))
place {
    source: stock, name: base, rigid_body: {kind: static},
    children: [place {
        source: stock, name: arm, translate: [0, 3m, 0], collision: hull,
        rigid_body: {kind: dynamic, mass_kg: 2},
        joint: {name: hinge, kind: revolute, axis: [0, 1, 0], limits: {lower: -30deg, upper: 90deg, effort: 100Nm, velocity: 10rad/s}},
        children: [place {
            source: stock, name: slider, translate: [2m, 200mm, 0], collision: hull,
            rigid_body: {kind: dynamic, mass_kg: 1},
            joint: {name: rail, kind: prismatic, axis: [-1, 0, 0], limits: {lower: 0mm, upper: travel, effort: 100N, velocity: 10m/s}}
        }]
    }]
}
"""


def test_joint_pose_composes_rotation_and_translation_in_the_link_hierarchy():
    scene = model.compile_recipe_text(ARM).scene
    ids = {node.name: node.id for node in scene.nodes}
    rest = scene.evaluate_joint_pose({})
    posed = scene.evaluate_joint_pose({"hinge": pi / 2, "rail": 0.25})
    assert rest[ids["slider"]][3] == pytest.approx([2.0, 3.2, 0.0, 1.0])
    assert posed[ids["base"]] == rest[ids["base"]]
    assert posed[ids["arm"]][0] == pytest.approx([0.0, 0.0, -1.0, 0.0])
    assert posed[ids["slider"]][3] == pytest.approx([0.0, 3.2, -1.75, 1.0])
    assert scene.evaluate_joint_pose({}) == rest


def test_sweep_reports_sampled_motion_collisions_and_neighbor_exemptions():
    clean = model.compile_recipe_text(ARM).scene.analyze_kinematic_sweep(samples_per_joint=5)
    assert isinstance(clean, KinematicSweepReport)
    assert clean.coverage == "sampled"
    assert clean.passed and not clean.incomplete
    assert clean.movable_joints == ["hinge", "rail"]
    assert clean.samples_per_joint == 5
    assert clean.pose_evaluations == 20
    assert clean.max_step_m == pytest.approx(0.0625)
    assert clean.max_step_rad == pytest.approx(pi / 6)
    assert clean.collisions == ()

    colliding = model.compile_recipe_text(ARM, params={"travel": 1.5}).scene
    failed = colliding.analyze_kinematic_sweep(samples_per_joint=5, check_pairs=False)
    assert not failed.passed and not failed.incomplete
    assert failed.pose_evaluations == 11
    assert failed.collisions
    assert all(
        hit.classification == "intersecting"
        and hit.is_direct_joint_neighbor
        and hit.joint_values["rail"] > 0
        for hit in failed.collisions
    )
    exempted = colliding.analyze_kinematic_sweep(
        samples_per_joint=5,
        check_pairs=False,
        exempt_direct_joint_neighbors=True,
    )
    assert exempted.passed and len(exempted.collisions) == len(failed.collisions)

    token = CancellationToken()
    token.cancel()
    with pytest.raises(BaoziCancelledError):
        colliding.evaluate_joint_pose({"rail": 0.25}, cancellation=token)
    with pytest.raises(BaoziCancelledError):
        colliding.analyze_kinematic_sweep(cancellation=token)


COLLISION_BOXES = b"""<robot name="boxes">
  <link name="base">
    <visual><origin xyz="-3 0 0"/><geometry><box size="0.2 0.2 0.2"/></geometry></visual>
    <collision><geometry><box size="1 1 1"/></geometry></collision>
  </link>
  <link name="slider">
    <visual><origin xyz="3 0 0"/><geometry><box size="0.2 0.2 0.2"/></geometry></visual>
    <collision><origin xyz="0.4 0.15 0.12"/><geometry><box size="1 1 1"/></geometry></collision>
  </link>
  <joint name="slide" type="prismatic"><parent link="base"/><child link="slider"/>
    <axis xyz="1 0 0"/><limit lower="-0.1" upper="0.1" effort="2" velocity="1"/>
  </joint>
</robot>"""

MJCF_COLLISION_BOXES = b"""<mujoco model="boxes"><worldbody>
  <body name="base">
    <geom type="box" size="0.1 0.1 0.1" pos="-3 0 0" contype="0" conaffinity="0" mass="0"/>
    <geom type="box" size="0.5 0.5 0.5" group="3"/>
    <body name="slider">
      <joint name="slide" type="slide" axis="1 0 0" range="-0.1 0.1"/>
      <geom type="box" size="0.1 0.1 0.1" pos="3 0 0" contype="0" conaffinity="0" mass="0"/>
      <geom type="box" size="0.5 0.5 0.5" pos="0.4 0.15 0.12" group="3"/>
    </body>
  </body>
</worldbody></mujoco>"""


@pytest.mark.parametrize("from_file", [False, True])
@pytest.mark.parametrize("name,data", [("boxes.urdf", COLLISION_BOXES), ("boxes.mjcf", MJCF_COLLISION_BOXES)])
def test_load_can_include_collision_geometry_for_kinematic_sweeps(tmp_path, from_file, name, data):
    if from_file:
        path = tmp_path / name
        path.write_bytes(data)

        def load(**options):
            return load_file(path, **options).scene
    else:
        def load(**options):
            return load_bytes(name, data, **options).scene

    default = load()
    assert len(default.meshes) == 2
    assert not default.analyze_kinematic_sweep().collisions

    collision_scene = load(include_collision_geometry=True)
    assert len(collision_scene.meshes) == 4
    sweep = collision_scene.analyze_kinematic_sweep()
    assert not sweep.passed and not sweep.incomplete
    assert sweep.movable_joints == ["slide"]
    assert any(hit.pose_label == "rest" and hit.classification == "intersecting" for hit in sweep.collisions)


@pytest.mark.parametrize(
    ("extension", "root_tag", "reference"),
    [("urdf", "robot", "filename"), ("mjcf", "mujoco", "file")],
)
def test_robotics_export_file_delivers_flat_stl_sidecars(tmp_path, extension, root_tag, reference):
    scene = model.compile_recipe_text(ARM).scene
    path = tmp_path / f"arm.{extension}"
    mode = "strict" if extension == "urdf" else "lenient"
    report = scene.export_file(path, mode=mode)
    root = ElementTree.parse(path).getroot()
    assert root.tag == root_tag
    assert report.format == extension
    sidecars = [mesh.attrib[reference] for mesh in root.iter("mesh") if reference in mesh.attrib]
    assert len(sidecars) == len(set(sidecars)) == 6
    assert set(sidecars) == set(report.written_sidecars)
    assert {joint.attrib["name"] for joint in root.iter("joint")} == {"hinge", "rail"}
    for name in sidecars:
        assert Path(name).name == name and name.endswith(".stl")
        bytes_ = (tmp_path / name).read_bytes()
        assert int.from_bytes(bytes_[80:84], "little") == 12
        assert len(bytes_) == 84 + 12 * 50
    imported = load_file(path, include_collision_geometry=True).scene
    imported.validate()
    assert imported.analyze_kinematic_sweep().movable_joints == ["hinge", "rail"]
