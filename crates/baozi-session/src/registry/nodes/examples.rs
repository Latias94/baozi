use serde_json::{Value, json};

pub(super) fn documentation(name: &str) -> (&'static str, Value) {
    let sketch = json!({"outer": [[0, 0], [1, 0], [0, 1]]});
    match name {
        "box" => ("Make an origin-centered box", json!({"size": [1, 2, 3]})),
        "chamfered_box" => (
            "Make a box with flat corner and edge bevels",
            json!({"size": [1, 2, 3], "chamfer": 0.05}),
        ),
        "cylinder" => (
            "Make a straight or tapered cylinder along the recipe's up axis",
            json!({"radius_bottom": 0.5, "radius_top": 0.4, "height": 1, "segments": 24, "circumscribed": true}),
        ),
        "cone" => (
            "Make a cone with its apex along the recipe's up axis",
            json!({"radius": 0.5, "height": 1, "segments": 24}),
        ),
        "sphere" => (
            "Make an origin-centered sphere",
            json!({"radius": 0.5, "segments_u": 24, "segments_v": 12}),
        ),
        "capsule" => (
            "Make a cylinder with hemispherical ends",
            json!({"radius": 0.25, "cylinder_height": 1, "segments_u": 24, "segments_v": 12}),
        ),
        "torus" => (
            "Make an origin-centered torus around the recipe's up axis",
            json!({"major_radius": 1, "minor_radius": 0.2, "major_segments": 24, "minor_segments": 12}),
        ),
        "extrude" => (
            "Extrude a sketch along the recipe's up axis with optional chamfered or rounded cap edges",
            json!({"profile": sketch, "height": 1, "top_fillet_m": 0.05, "fillet_segments": 4}),
        ),
        "revolve" => (
            "Revolve a radius-height loop around the recipe's up axis",
            json!({"points_rz": [[0.5, 0], [1, 0], [1, 1], [0.5, 1]], "segments": 24}),
        ),
        "sweep" => (
            "Sweep a sketch along a polyline or declarative curve with optional profile scaling",
            json!({"profile": sketch, "path": {"kind":"polyline_3d", "points":[[0,0,0],[0,0,2],[2,0,2]],
                "bend_radius_m":0.75, "segments_per_bend":8},
                "profile_scale_curve": [[0,1],[0.5,0.7],[1,1]]}),
        ),
        "loft" => (
            "Loft ordered placed sketches into a solid",
            json!({"sections": [{"profile": sketch}, {"profile": sketch, "transform": {"translate": [0, 1, 0]}}]}),
        ),
        "skeleton_hull" => (
            "Build a closed branching control cage with elliptical rings and quad strips. BZI positions and radius pairs accept length units.",
            json!({"nodes": [
                {"id": "base", "position": [0, 0, 0], "radius": [0.02, 0.015]},
                {"id": "fork", "parent": "base", "position": [0, 0.15, 0], "radius": [0.02, 0.015]},
                {"id": "left", "parent": "fork", "position": [-0.1, 0.26, 0], "radius": [0.01, 0.008]},
                {"id": "right", "parent": "fork", "position": [0.1, 0.26, 0], "radius": [0.01, 0.008]}
            ], "segments": 8, "cap_style": "flat"}),
        ),
        "shell" => (
            "Offset a polygon solid into a wall shell",
            json!({"source": "body", "thickness": 0.05, "open_faces": {"facing": {"dir": [0, 1, 0], "angle_tol_deg": 10}}}),
        ),
        "inset_faces" => (
            "Set back selected faces and optionally move their caps along the face normal",
            json!({"source": "body", "selector": "top", "distance": 0.02, "depth": -0.01}),
        ),
        "extrude_faces" => (
            "Extrude selected face regions and optionally scale their caps",
            json!({"source": "body", "selector": {"and": ["top", {"from_part": "body"}]}, "distance": 0.02, "scale": 0.9}),
        ),
        "face_feature" => (
            "Cut a pocket or add a boss on a workplane. In BZI, use `face_frame(body, top, allow_multi_region = true)` to place a frame across disconnected coplanar faces.",
            json!({"source": "body", "selector": {"facing": {"dir": [0, 0, 1], "angle_tol_deg": 5}},
                "operation": {"kind": "cut_extrude", "profile": {"outer": [[-0.03, -0.02], [0.03, -0.02], [0.03, 0.02], [-0.03, 0.02]]}, "depth": 0.004},
                "assertion": "non_empty", "tag": "screen_pocket"}),
        ),
        "deform" => (
            "Bend, twist, or taper a polygon solid",
            json!({"source": "body", "deform": {"kind": "twist", "axis": "y", "angle_deg": 30}}),
        ),
        "lattice_deform" => (
            "Displace a solid and its sockets with a Bernstein lattice. Offsets use X-fastest order, ix + dims[0] * (iy + dims[1] * iz).",
            json!({"source": "body", "dims": [2, 2, 2], "offsets": [
                [0,0,0], [0,0,0], [0,0,0], [0,0,0], [0,0,0], [0,0,0], [0,0.1,0], [0,0.1,0]
            ], "mirror_x": true}),
        ),
        "transfer_normals" => (
            "Project shading normals from a sphere, ellipsoid, or proxy surface onto selected faces.",
            json!({"source": "body", "mode": {"kind": "sphere", "center": [0, 0, 0], "radii": [1, 2, 1]}, "blend": 1.0}),
        ),
        "bevel_edges" => (
            concat!(
                "Bevel selected convex or concave edges on a closed polygon solid. ",
                "Use 1 segment for a flat chamfer or 2 to 64 for a circular-arc fillet. ",
                "In BZI, `body | bevel_edges(concave, 3mm, 4)` applies a four-segment concave fillet."
            ),
            json!({"source": "body", "selector": "convex", "width": 0.05}),
        ),
        "subdivide" => (
            "Refine a closed polygon mesh with optional creases",
            json!({"source": "body", "levels": 1, "creases": [{"selector": "convex", "weight": 1}]}),
        ),
        "transform" => (
            "Transform a definition in its local space",
            json!({"source": "body", "transform": {"translate": [0, 1, 0]}}),
        ),
        "align" => (
            "Translate a definition to align selected bounds anchors with another definition",
            json!({"source": "lid", "target": "body", "y": {"source": "min", "target": "max", "offset": 0.001}}),
        ),
        "mirror" => (
            "Reflect a definition across a local axis plane",
            json!({"source": "body", "axis": "x"}),
        ),
        "paint_material" => (
            "Assign a material to selected logical faces",
            json!({"source": "body", "selector": "all", "material": "steel"}),
        ),
        "tag_faces" => (
            "Tag selected logical faces",
            json!({"source": "body", "selector": {"not": {"material": 1}}, "tag": "cap"}),
        ),
        "as_origin" => (
            "Give a solid or group one provenance name for face and Boolean seam selectors",
            json!({"source": "boss", "origin": "boss_fl"}),
        ),
        "array_linear" => (
            "Repeat a definition along a vector",
            json!({"source": "body", "count": 4, "step": [2, 0, 0]}),
        ),
        "array_radial" => (
            "Repeat a definition around an axis",
            json!({"source": "body", "count": 4, "axis": [0, 1, 0], "angle_deg": 180}),
        ),
        "define_sockets" => (
            "Define named attachment frames on a definition",
            json!({"source": "body", "sockets": [{"name": "top", "origin": [0, 0.5, 0], "up": [0, 1, 0], "forward": [0, 0, 1]}]}),
        ),
        "boolean" => (
            "Combine closed solids with a Boolean operation",
            json!({"operation": "difference", "left": "body", "right": "tool"}),
        ),
        "group" => (
            "Assemble authored child placements in a shared local space",
            json!({"children": [{"source": "body", "name": "part"}]}),
        ),
        "place_on_top" => (
            "Align a child's bottom bounds to the target's top bounds",
            json!({"target": "body", "child": "cap", "child_name": "lid"}),
        ),
        "attach_socket" => (
            "Align a child socket to the target's mating frame",
            json!({"target": "body", "target_socket": {"anchor": "top_center"}, "child": "cap", "child_socket": {"anchor": "bottom_center"}}),
        ),
        "external_part" => (
            "Place an external scene as an assembly",
            json!({"logical_ref": "parts/body.glb"}),
        ),
        "external_solid" => (
            "Extract a closed solid from an external scene",
            json!({"logical_ref": "parts/body.glb", "node_filter": "Body"}),
        ),
        "condition_external" => (
            "Run an ordered sequence of mesh cleanup steps on an evaluated external scene",
            json!({"source": "scan", "steps": [
                {"step": "remove_degenerates"},
                {"step": "weld_vertices"},
                {"step": "fix_infacing_normals"},
                {"step": "simplify", "target_ratio": 0.5, "max_error": 0.01},
                {"step": "recompute_normals", "smooth_angle_deg": 30, "recompute_tangents": true}
            ]}),
        ),
        "fit_bounds" => (
            "Uniformly scale a shape using its evaluated bounds, with optional centering and grounding",
            json!({"source": "body", "fit_box_m": [1, 2, 3], "ground_y": false}),
        ),
        "collision_proxy" => (
            "Approximate collision geometry with box, capsule, convex_hull, or convex_decomposition. BZI 1 accepts bare kinds with defaults and records such as { convex_hull: { max_vertices: 32 } } for tuning.",
            json!({"source": "body", "kind": "capsule", "margin_m": 0.02, "segments": 16}),
        ),
        "auto_uv" => (
            "Pack non-overlapping charts into UV0 using a uniform scale in local model space",
            json!({"source":"body", "angle_threshold_deg":45, "resolution":256, "gutter_px":4}),
        ),
        "bake_surface_maps" => (
            "Bake edge wear and cavity occlusion into base color and linear ORM textures. Roughness noise uses normalized persistence (0.1..=0.9) in BZI 1 and persistence_bp (100..=900) in JSON.",
            json!({"source":"body", "resolution":256, "edge_wear":{
                "wear_color":[0.5,0.5,0.5], "wear_roughness":0.35, "wear_metallic":1,
                "dihedral_threshold_deg":30, "wear_width_m":0.001, "intensity":0.8
            }, "cavity_ao":{
                "ao_darkening":0.2, "ao_roughness_boost":0.1, "ray_samples":8, "max_distance_m":0.02
            }}),
        ),
        "project_decal" => (
            "Project a vector decal into the atlas or onto a planar conformal mesh card",
            json!({"source":"body", "resolution":512, "face_selector":"all", "mode":"mesh_card",
                "projection":{"kind":"planar", "origin":[0,0,0], "u_axis":[1,0,0], "v_axis":[0,1,0],
                    "width_m":0.1, "height_m":0.05, "max_depth_m":0.01, "front_facing_only":true},
                "pattern":{"kind":"text", "text":"M10", "color":[1,1,1,1], "stroke_width":0.04}
            }),
        ),
        _ => panic!("missing registry documentation for node operation {name:?}"),
    }
}
