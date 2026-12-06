use serde_json::json;

use super::Operation;

mod nested;
mod patch_value;
pub(super) mod schema;
#[cfg(test)]
pub(super) mod tests;

pub use patch_value::parse_patch_value;

use nested::{ENGINES, axis};
use schema::*;

pub(crate) fn entries() -> Vec<Operation> {
    entries_with(&nested::definitions())
}

pub(super) fn all_definitions() -> Definitions {
    let mut defs = nested::definitions();
    let variants = entries_with(&defs)
        .into_iter()
        .map(|operation| {
            let mut schema = operation.schema;
            schema
                .as_object_mut()
                .expect("node schema is an object")
                .remove("$defs");
            schema
        })
        .collect::<Vec<_>>();
    defs.insert("node".into(), json!({"oneOf": variants}));
    defs
}

fn entries_with(defs: &Definitions) -> Vec<Operation> {
    let make = |name, description, fields, example| entry(name, description, fields, example, defs);
    let source = || req("source", text());
    let segments = || req("segments", u32_count());
    let assertion = || opt("assertion", reference("assertion").defaulted(json!("none")));
    let cylinder_height = || req("height", meters());
    let radius = || req("radius", meters());
    let sections = || {
        [
            req("segments_u", u32_count()),
            req("segments_v", u32_count()),
        ]
    };
    let profile = || req("profile", reference("profile"));
    let pair = || [req("target", text()), req("child", text())];
    let pair_names = || {
        [
            opt("target_name", nullable(text()).defaulted(json!(null))),
            opt("child_name", nullable(text()).defaulted(json!(null))),
        ]
    };
    let sketch = json!({"outer": [[0, 0], [1, 0], [0, 1]]});
    let mut entries = vec![
        make(
            "box",
            "Make an origin-centered box",
            vec![req("size", vector(3, meters()))],
            json!({"size": [1, 2, 3]}),
        ),
        make(
            "chamfered_box",
            "Make a box with flat corner and edge bevels",
            vec![req("size", vector(3, meters())), req("chamfer", meters())],
            json!({"size": [1, 2, 3], "chamfer": 0.05}),
        ),
        make(
            "cylinder",
            "Make a straight or tapered cylinder along Y",
            vec![
                req("radius_bottom", meters()),
                req("radius_top", meters()),
                cylinder_height(),
                segments(),
            ],
            json!({"radius_bottom": 0.5, "radius_top": 0.4, "height": 1, "segments": 24}),
        ),
        make(
            "cone",
            "Make a cone with its apex along positive Y",
            vec![radius(), cylinder_height(), segments()],
            json!({"radius": 0.5, "height": 1, "segments": 24}),
        ),
        make(
            "sphere",
            "Make an origin-centered sphere",
            [radius()].into_iter().chain(sections()).collect(),
            json!({"radius": 0.5, "segments_u": 24, "segments_v": 12}),
        ),
        make(
            "capsule",
            "Make a cylinder with hemispherical ends",
            [radius(), req("cylinder_height", meters())]
                .into_iter()
                .chain(sections())
                .collect(),
            json!({"radius": 0.25, "cylinder_height": 1, "segments_u": 24, "segments_v": 12}),
        ),
        make(
            "torus",
            "Make an origin-centered torus around Y",
            vec![
                req("major_radius", meters()),
                req("minor_radius", meters()),
                req("major_segments", u32_count()),
                req("minor_segments", u32_count()),
            ],
            json!({"major_radius": 1, "minor_radius": 0.2, "major_segments": 24, "minor_segments": 12}),
        ),
        make(
            "extrude",
            "Extrude a sketch along Y",
            vec![
                profile(),
                cylinder_height(),
                opt("top_chamfer", nullable(meters()).defaulted(json!(null))),
                opt("bottom_chamfer", nullable(meters()).defaulted(json!(null))),
            ],
            json!({"profile": sketch, "height": 1}),
        ),
        make(
            "revolve",
            "Revolve a radius-height loop around Y",
            vec![req("points_rz", array(vector(2, meters()))), segments()],
            json!({"points_rz": [[0.5, 0], [1, 0], [1, 1], [0.5, 1]], "segments": 24}),
        ),
        make(
            "sweep",
            "Sweep a sketch along a sampled spatial path",
            vec![
                profile(),
                req("path", reference("path")),
                opt("scale_end", nullable(scalar()).defaulted(json!(null))),
            ],
            json!({"profile": sketch, "path": {"points": [[0, 0, 0], [0, 1, 0]]}}),
        ),
        make(
            "loft",
            "Loft ordered placed sketches into a solid",
            vec![
                req("sections", array(reference("loft_section"))),
                opt("closed", boolean().defaulted(json!(false))),
                opt(
                    "resample_segments",
                    nullable(u32_count()).defaulted(json!(null)),
                ),
            ],
            json!({"sections": [{"profile": sketch}, {"profile": sketch, "transform": {"translate": [0, 1, 0]}}]}),
        ),
        make(
            "shell",
            "Offset a polygon solid into a wall shell",
            vec![
                source(),
                req("thickness", meters()),
                opt(
                    "direction",
                    choice(&["inward", "outward", "centered"]).defaulted(json!("inward")),
                ),
                opt(
                    "open_faces",
                    nullable(reference("face_selector")).defaulted(json!(null)),
                ),
                assertion(),
            ],
            json!({"source": "body", "thickness": 0.05, "open_faces": {"facing": {"dir": [0, 1, 0], "angle_tol_deg": 10}}}),
        ),
        make(
            "deform",
            "Bend, twist, or taper a polygon solid",
            vec![
                source(),
                req("deform", reference("deform")),
                opt("segments", nullable(u32_count()).defaulted(json!(null))),
            ],
            json!({"source": "body", "deform": {"kind": "twist", "axis": "y", "angle_deg": 30}}),
        ),
        make(
            "bevel_edges",
            "Bevel selected convex logical edges",
            vec![
                source(),
                req("selector", reference("edge_selector")),
                req("width", meters()),
                opt("segments", u32_count().defaulted(json!(1))),
                assertion(),
            ],
            json!({"source": "body", "selector": "convex", "width": 0.05}),
        ),
        make(
            "subdivide",
            "Refine a closed polygon mesh with optional creases",
            vec![
                source(),
                req("levels", u32_count()),
                opt(
                    "scheme",
                    choice(&["catmull_clark", "loop"]).defaulted(json!("catmull_clark")),
                ),
                opt("creases", array(reference("crease")).defaulted(json!([]))),
                opt("smooth_normals", boolean().defaulted(json!(true))),
            ],
            json!({"source": "body", "levels": 1, "creases": [{"selector": "convex", "weight": 1}]}),
        ),
        make(
            "transform",
            "Transform a definition in its local space",
            vec![source(), req("transform", reference("transform"))],
            json!({"source": "body", "transform": {"translate": [0, 1, 0]}}),
        ),
        make(
            "mirror",
            "Reflect a definition across a local axis plane",
            vec![source(), req("axis", axis())],
            json!({"source": "body", "axis": "x"}),
        ),
        make(
            "paint_material",
            "Assign a material to selected logical faces",
            vec![
                source(),
                req("selector", reference("face_selector")),
                req("material", text()),
                assertion(),
            ],
            json!({"source": "body", "selector": "all", "material": "steel"}),
        ),
        make(
            "tag_faces",
            "Tag selected logical faces",
            vec![
                source(),
                req("selector", reference("face_selector")),
                req("tag", text()),
                assertion(),
            ],
            json!({"source": "body", "selector": {"not": {"material": 1}}, "tag": "cap"}),
        ),
        make(
            "array_linear",
            "Repeat a definition along a vector",
            vec![
                source(),
                req("count", count()),
                req("step", vector(3, meters())),
            ],
            json!({"source": "body", "count": 4, "step": [2, 0, 0]}),
        ),
        make(
            "array_radial",
            "Repeat a definition around an axis",
            vec![
                source(),
                req("count", count()),
                req("axis", vector(3, scalar())),
                req("angle_deg", degrees()),
            ],
            json!({"source": "body", "count": 4, "axis": [0, 1, 0], "angle_deg": 180}),
        ),
        make(
            "define_sockets",
            "Define named attachment frames on a definition",
            vec![source(), req("sockets", array(reference("socket")))],
            json!({"source": "body", "sockets": [{"name": "top", "origin": [0, 0.5, 0], "up": [0, 1, 0], "forward": [0, 0, 1]}]}),
        ),
        make(
            "boolean",
            "Combine closed solids with a Boolean operation",
            vec![
                req(
                    "operation",
                    choice(&["union", "difference", "intersection"]),
                ),
                req("left", text()),
                req("right", text()),
                opt("engine", nullable(choice(ENGINES)).defaulted(json!(null))),
            ],
            json!({"operation": "difference", "left": "body", "right": "tool"}),
        ),
        make(
            "group",
            "Assemble authored child placements in a shared local space",
            vec![req("children", array(reference("placement")))],
            json!({"children": [{"source": "body", "name": "part"}]}),
        ),
        make(
            "place_on_top",
            "Align a child's bottom bounds to the target's top bounds",
            pair()
                .into_iter()
                .chain([opt("gap", meters().defaulted(json!(0)))])
                .chain(pair_names())
                .collect(),
            json!({"target": "body", "child": "cap", "child_name": "lid"}),
        ),
        make(
            "attach_socket",
            "Align a child socket to the target's mating frame",
            pair()
                .into_iter()
                .chain([
                    req("target_socket", reference("socket_ref")),
                    req("child_socket", reference("socket_ref")),
                ])
                .chain(pair_names())
                .collect(),
            json!({"target": "body", "target_socket": {"anchor": "top_center"}, "child": "cap", "child_socket": {"anchor": "bottom_center"}}),
        ),
        make(
            "external_part",
            "Place an external scene as an assembly",
            vec![req("logical_ref", text())],
            json!({"logical_ref": "parts/body.glb"}),
        ),
        make(
            "external_solid",
            "Extract a closed solid from an external scene",
            vec![
                req("logical_ref", text()),
                opt("node_filter", nullable(text()).defaulted(json!(null))),
                opt("material", nullable(text()).defaulted(json!(null))),
            ],
            json!({"logical_ref": "parts/body.glb", "node_filter": "Body"}),
        ),
    ];
    entries.extend(nested::kitbash_entries(defs));
    entries
}
