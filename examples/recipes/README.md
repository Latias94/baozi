# Baozi recipes

These standalone `bzi 1` recipes use millimeters for dimensions. See the [BZI language reference](../../docs/bzi-language.md) for syntax and operators.

| Hero benchmark | Features | Delta-Edit parameters |
| --- | --- | --- |
| [IP67 Industrial Junction Box](hero_industrial_junction_box.bzi) | Hollow ribbed casting with slotted mounting ears, provenance-selected gland boss fillets, a gasket channel, and a baked finish | `box_width=195mm`, `box_depth=135mm`, `box_height=76mm`, `wall_thickness=7mm` |
| [Field Telemetry Case OPS-07](hero_scifi_equipment_case.bzi) | Hollow clamshell, foam equipment bays, recessed latches, a tapered sweep handle, and a lid decal | `case_width=280mm`, `case_depth=195mm`, `case_height=104mm` |
| [Baozi R4 Desktop Manipulator](hero_desktop_robot_arm_4dof.bzi) | Four movable joints, closed-solid mass properties, and conservative convex collision geometry | `upper_arm_len=200mm`, `forearm_len=170mm`, `wrist_stroke=45mm` |

Run the junction box contact gate with resized dimensions from the repository root.

```sh
baozi build examples/recipes/hero_industrial_junction_box.bzi --out junction.glb \
  --dry-run --lint --check-contacts --json \
  --param box_width=195mm --param box_depth=135mm \
  --param box_height=76mm --param wall_thickness=7mm
```

Build the telemetry case to GLB and inspect the equipment bays in a world-space cutaway.

```sh
baozi build examples/recipes/hero_scifi_equipment_case.bzi --out case.glb
baozi render case.glb case-cutaway.png --mode shaded --view iso \
  --clip-plane 0,0,1,0 --studio-ibl --ssao --size 768
```

The arm exports to GLB, USDZ, URDF, and MJCF. Keep the URDF and MJCF STL sidecars next to their XML files. The default sweep evaluates both single-joint and pairwise poses.

```sh
baozi build examples/recipes/hero_desktop_robot_arm_4dof.bzi --out arm.urdf \
  --lint --check-contacts --kinematic-sweep --json
baozi lint arm.urdf --kinematic-sweep
```

The smaller recipes cover [fasteners and a rubber foot](std_fasteners.bzi), a [parametric spur gear](std_spur_gear.bzi), and a [rangefinder with baked maps and decals](reverse_hybrid_camera_body.bzi).
