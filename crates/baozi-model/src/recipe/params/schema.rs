use serde_json::{Map as JsonMap, Value};

#[derive(Clone, Copy)]
pub(in crate::recipe) enum Scalar {
    Float,
    Float32,
    U32,
    U64,
    Usize,
    Bool,
    String,
}

#[derive(Clone, Copy)]
pub(in crate::recipe) enum Shape {
    Scalar(Scalar),
    Array(&'static Shape),
    Map(&'static Shape),
    Record(fn(&str) -> Shape),
    Node,
    Selector,
    EdgeSelector,
    Assertion,
    SocketRef,
    Literal,
}

use Scalar::{Bool, Float, Float32, String as Text, U32, U64, Usize};
use Shape::{Array, Literal, Map, Record, Scalar as Leaf};

const F64: Shape = Leaf(Float);
const F32: Shape = Leaf(Float32);
const VECTOR: Shape = Array(&F64);
const VECTOR32: Shape = Array(&F32);
const POINTS: Shape = Array(&VECTOR);
const SAMPLES: Shape = Array(&VECTOR32);
const PLACEMENT: Shape = Record(placement);
const MATERIAL: Shape = Record(material);
const SOCKET: Shape = Record(socket);
const TRACK: Shape = Record(track);
const SELECTOR: Shape = Shape::Selector;

pub(in crate::recipe) const ROOT: Shape = Record(recipe);

fn recipe(key: &str) -> Shape {
    match key {
        "name" => Leaf(Text),
        "defs" => Map(&Shape::Node),
        "materials" => Map(&MATERIAL),
        "roots" => Array(&PLACEMENT),
        "animations" => Array(&TRACK),
        "motions" => Array(&Record(motion)),
        "textures" => Map(&Record(texture)),
        "skeletons" => Map(&Record(skeleton)),
        _ => Literal,
    }
}

fn placement(key: &str) -> Shape {
    match key {
        "name" | "source" | "material" => Leaf(Text),
        "ground" => Leaf(Bool),
        "transform" => Record(transform),
        "children" => Array(&PLACEMENT),
        "attach" => Record(attach),
        "skin" => Record(skin),
        _ => Literal,
    }
}

fn transform(key: &str) -> Shape {
    match key {
        "translate" | "rotate_deg" | "scale" => VECTOR,
        _ => Literal,
    }
}

fn material(key: &str) -> Shape {
    match key {
        "base_color" | "emissive" => VECTOR32,
        "metallic"
        | "roughness"
        | "emissive_strength"
        | "ior"
        | "transmission"
        | "clearcoat"
        | "clearcoat_roughness"
        | "normal_scale"
        | "occlusion_strength" => F32,
        "base_color_texture"
        | "metallic_roughness_texture"
        | "normal_texture"
        | "emissive_texture"
        | "occlusion_texture" => Record(texture_slot),
        "alpha_mode" => Record(alpha_mode),
        "unlit" => Leaf(Bool),
        "double_sided" => Leaf(Bool),
        _ => Literal,
    }
}

fn profile(key: &str) -> Shape {
    match key {
        "outer" => POINTS,
        "holes" => Array(&POINTS),
        _ => Literal,
    }
}

fn path(key: &str) -> Shape {
    match key {
        "points" => POINTS,
        "up_hint" => VECTOR,
        "twist_deg" => F64,
        "closed" => Leaf(Bool),
        _ => Literal,
    }
}

fn section(key: &str) -> Shape {
    match key {
        "profile" => Record(profile),
        "transform" => Record(transform),
        "seam_index" => Leaf(Usize),
        _ => Literal,
    }
}

fn deform(key: &str) -> Shape {
    match key {
        "angle_deg" => F64,
        "scale_start" | "scale_end" => VECTOR,
        _ => Literal,
    }
}

fn face_tag(key: &str) -> Shape {
    match key {
        "tag" | "match_mode" => Leaf(Text),
        _ => Literal,
    }
}

fn socket(key: &str) -> Shape {
    match key {
        "name" => Leaf(Text),
        "origin" | "up" | "forward" => VECTOR,
        _ => Literal,
    }
}

fn track(key: &str) -> Shape {
    match key {
        "clip" | "target" | "interpolation" => Leaf(Text),
        "timestamps" => VECTOR,
        "values" => Record(track_values),
        _ => Literal,
    }
}

fn track_values(key: &str) -> Shape {
    match key {
        "translation" | "rotation" | "scale" => SAMPLES,
        "axis_angle_deg" => Record(axis_angle),
        "euler_deg" => Record(euler),
        _ => Literal,
    }
}

fn axis_angle(key: &str) -> Shape {
    match key {
        "axis" | "angles_deg" => VECTOR,
        _ => Literal,
    }
}

fn euler(key: &str) -> Shape {
    match key {
        "order" => Leaf(Text),
        "values" => POINTS,
        _ => Literal,
    }
}

fn motion(key: &str) -> Shape {
    match key {
        "clip" | "target" | "extrapolation" => Leaf(Text),
        "axis" | "center" => VECTOR,
        "channel" => Record(motion_channel),
        "start_time" | "duration" | "start_angle_deg" | "angle_deg" | "max_step_deg"
        | "amplitude" | "cycles" | "phase_deg" => F64,
        "samples_per_cycle" | "samples" => Leaf(Usize),
        "orient_to_tangent" => Leaf(Bool),
        _ => Literal,
    }
}

fn motion_channel(key: &str) -> Shape {
    if key == "axis" { VECTOR } else { Literal }
}

fn attach(key: &str) -> Shape {
    match key {
        "parent_socket" | "child_socket" => Shape::SocketRef,
        "gap" => F64,
        _ => Literal,
    }
}

fn cleanup_step(key: &str) -> Shape {
    match key {
        "target_ratio" | "max_error" | "smooth_angle_deg" => F64,
        "target_triangles" => Leaf(U32),
        "lock_boundaries" | "lock_seams" | "overwrite_existing" | "recompute_tangents" => {
            Leaf(Bool)
        }
        _ => Literal,
    }
}

fn skeleton(key: &str) -> Shape {
    if key == "joints" {
        Array(&Record(joint))
    } else {
        Literal
    }
}

fn joint(key: &str) -> Shape {
    match key {
        "name" | "parent" => Leaf(Text),
        "transform" => Record(transform),
        _ => Literal,
    }
}

fn skin(key: &str) -> Shape {
    match key {
        "skeleton" => Leaf(Text),
        "weights" => Record(weights),
        _ => Literal,
    }
}

fn weights(key: &str) -> Shape {
    match key {
        "joint" | "fallback_joint" => Leaf(Text),
        "axis" => VECTOR,
        "stops" => Array(&Record(weight_stop)),
        "smoothstep" => Leaf(Bool),
        "falloff" => F64,
        "max_influences" => Leaf(Usize),
        "rules" => Map(&Leaf(Text)),
        _ => Literal,
    }
}

fn weight_stop(key: &str) -> Shape {
    match key {
        "coord" => F64,
        "joint" => Leaf(Text),
        _ => Literal,
    }
}

fn texture(key: &str) -> Shape {
    match key {
        "width" | "height" | "streaks" | "count" => Leaf(U32),
        "tiles" => Array(&Leaf(U32)),
        "seed" => Leaf(U64),
        "axis" => Leaf(Text),
        "color_a" | "color_b" | "brick_color" | "mortar_color" => VECTOR32,
        "line_width" | "mortar_width" | "occlusion" | "roughness" | "metallic" | "strength" => F32,
        "height_source" => Record(height_source),
        _ => Literal,
    }
}

fn height_source(key: &str) -> Shape {
    match key {
        "cycles" => Array(&Leaf(U32)),
        "streaks" => Leaf(U32),
        "seed" => Leaf(U64),
        _ => Literal,
    }
}

fn texture_slot(key: &str) -> Shape {
    match key {
        "texture" => Leaf(Text),
        "uv_set" => Leaf(U32),
        "offset" | "scale" => VECTOR32,
        "rotation_deg" => F32,
        _ => Literal,
    }
}

fn alpha_mode(key: &str) -> Shape {
    if key == "cutoff" { F32 } else { Literal }
}

fn crease(key: &str) -> Shape {
    match key {
        "selector" => Shape::EdgeSelector,
        "weight" => F64,
        "assertion" => Shape::Assertion,
        _ => Literal,
    }
}

fn selector_fields(key: &str) -> Shape {
    match key {
        "dir" | "min" | "max" => VECTOR,
        "angle_tol_deg" => Leaf(Float),
        _ => Literal,
    }
}

pub(in crate::recipe) struct NodeFields {
    allowed: &'static [&'static str],
    mirror: bool,
    edge_selector: bool,
}

impl NodeFields {
    pub(in crate::recipe) fn new(op: &str) -> Self {
        let allowed: &'static [&'static str] = match op {
            "box" => &["size"],
            "chamfered_box" => &["size", "chamfer"],
            "cylinder" => &["radius_bottom", "radius_top", "height", "segments"],
            "cone" => &["radius", "height", "segments"],
            "sphere" => &["radius", "segments_u", "segments_v"],
            "capsule" => &["radius", "cylinder_height", "segments_u", "segments_v"],
            "torus" => &[
                "major_radius",
                "minor_radius",
                "major_segments",
                "minor_segments",
            ],
            "extrude" => &["profile", "height", "top_chamfer", "bottom_chamfer"],
            "sweep" => &["profile", "path", "scale_end"],
            "loft" => &["sections", "closed", "resample_segments"],
            "shell" => &[
                "source",
                "thickness",
                "direction",
                "open_faces",
                "assertion",
            ],
            "deform" => &["source", "deform", "segments"],
            "bevel_edges" => &["source", "selector", "width", "segments", "assertion"],
            "subdivide" => &["source", "levels", "scheme", "creases", "smooth_normals"],
            "revolve" => &["points_rz", "segments"],
            "transform" => &["source", "transform"],
            "mirror" => &["source", "axis"],
            "paint_material" => &["source", "selector", "material", "assertion"],
            "tag_faces" => &["source", "selector", "tag", "assertion"],
            "array_linear" => &["source", "count", "step"],
            "array_radial" => &["source", "count", "axis", "angle_deg"],
            "define_sockets" => &["source", "sockets"],
            "boolean" => &["operation", "left", "right", "engine"],
            "group" => &["children"],
            "place_on_top" => &["target", "child", "gap", "target_name", "child_name"],
            "attach_socket" => &[
                "target",
                "child",
                "target_socket",
                "child_socket",
                "target_name",
                "child_name",
            ],
            "external_part" => &["logical_ref"],
            "external_solid" => &["logical_ref", "node_filter", "material"],
            "condition_external" => &["source", "steps"],
            "fit_bounds" => &[
                "source",
                "target_extent_m",
                "fit_box_m",
                "center_xz",
                "ground_y",
            ],
            "collision_proxy" => &["source", "kind", "margin_m", "segments"],
            _ => &[],
        };
        Self {
            allowed,
            mirror: op == "mirror",
            edge_selector: op == "bevel_edges",
        }
    }

    pub(in crate::recipe) fn accepts_source(&self) -> bool {
        self.allowed.contains(&"source")
    }

    pub(in crate::recipe) fn field(&self, key: &str) -> Shape {
        if !self.allowed.contains(&key) {
            return Literal;
        }
        match key {
            "size" | "step" | "fit_box_m" => VECTOR,
            "axis" if self.mirror => Leaf(Text),
            "axis" => VECTOR,
            "chamfer" | "radius_bottom" | "radius_top" | "height" | "radius"
            | "cylinder_height" | "major_radius" | "minor_radius" | "top_chamfer"
            | "bottom_chamfer" | "angle_deg" | "gap" => Leaf(Float),
            "segments" | "segments_u" | "segments_v" | "major_segments" | "minor_segments"
            | "levels" => Leaf(U32),
            "count" => Leaf(Usize),
            "source" | "material" | "tag" | "operation" | "left" | "right" | "engine"
            | "target" | "child" | "logical_ref" | "node_filter" | "target_name" | "child_name"
            | "scheme" | "kind" => Leaf(Text),
            "path" => Record(path),
            "deform" => Record(deform),
            "sections" => Array(&Record(section)),
            "closed" | "smooth_normals" | "center_xz" | "ground_y" => Leaf(Bool),
            "creases" => Array(&Record(crease)),
            "width" | "thickness" | "scale_end" | "target_extent_m" | "margin_m" => F64,
            "resample_segments" => Leaf(U32),
            "profile" => Record(profile),
            "points_rz" => POINTS,
            "transform" => Record(transform),
            "selector" if self.edge_selector => Shape::EdgeSelector,
            "selector" | "open_faces" => Shape::Selector,
            "assertion" => Shape::Assertion,
            "sockets" => Array(&SOCKET),
            "steps" => Array(&Record(cleanup_step)),
            "children" => Array(&PLACEMENT),
            "target_socket" | "child_socket" => Shape::SocketRef,
            _ => Literal,
        }
    }
}

impl Shape {
    pub(in crate::recipe) fn field(self, key: &str) -> Shape {
        match self {
            Self::Map(shape) => *shape,
            Self::Record(fields) => fields(key),
            Self::Selector => match key {
                "facing" | "in_box" => Record(selector_fields),
                "tag" => Leaf(Text),
                "material" => Leaf(U32),
                "area_gt" => Leaf(Float),
                "and" | "or" => Array(&SELECTOR),
                "not" => Self::Selector,
                _ => Literal,
            },
            Self::EdgeSelector => match key {
                "dihedral_angle_gt" => F64,
                "face_tag" => Record(face_tag),
                "and" | "or" => Array(&Self::EdgeSelector),
                "not" => Self::EdgeSelector,
                _ => Literal,
            },
            Self::Assertion if key == "exact_count" => Leaf(Usize),
            Self::SocketRef if matches!(key, "named" | "anchor") => Leaf(Text),
            _ => Literal,
        }
    }

    pub(super) fn marker_scalar(self, object: &JsonMap<String, Value>) -> Option<Scalar> {
        match self {
            Self::Scalar(scalar) => Some(scalar),
            // Externally tagged enums may have scalar unit variants. Their tag objects
            // remain structural unless they contain a template directive.
            Self::Selector | Self::EdgeSelector | Self::Assertion
                if object.keys().any(|key| key.starts_with('$')) =>
            {
                Some(Text)
            }
            _ => None,
        }
    }
}
