use serde_json::Value;

#[derive(Clone, Copy)]
pub(super) enum Scalar {
    Float,
    Float32,
    U32,
    Usize,
    Bool,
    String,
}

#[derive(Clone, Copy)]
pub(super) enum Shape {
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

use Scalar::{Bool, Float, Float32, String as Text, U32, Usize};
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

pub(super) const ROOT: Shape = Record(recipe);

fn recipe(key: &str) -> Shape {
    match key {
        "name" => Leaf(Text),
        "defs" => Map(&Shape::Node),
        "materials" => Map(&MATERIAL),
        "roots" => Array(&PLACEMENT),
        "animations" => Array(&TRACK),
        _ => Literal,
    }
}

fn placement(key: &str) -> Shape {
    match key {
        "name" | "source" | "material" => Leaf(Text),
        "ground" => Leaf(Bool),
        "transform" => Record(transform),
        "children" => Array(&PLACEMENT),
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
        "metallic" | "roughness" => Leaf(Float32),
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

pub(super) struct NodeFields {
    allowed: &'static [&'static str],
    mirror: bool,
    edge_selector: bool,
}

impl NodeFields {
    pub(super) fn new(op: &str) -> Self {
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
            "place_on_top" => &["target", "child", "gap"],
            "attach_socket" => &["target", "child", "target_socket", "child_socket"],
            "external_part" => &["logical_ref"],
            "external_solid" => &["logical_ref", "node_filter", "material"],
            _ => &[],
        };
        Self {
            allowed,
            mirror: op == "mirror",
            edge_selector: op == "bevel_edges",
        }
    }

    pub(super) fn field(&self, key: &str) -> Shape {
        if !self.allowed.contains(&key) {
            return Literal;
        }
        match key {
            "size" | "step" => VECTOR,
            "axis" if self.mirror => Leaf(Text),
            "axis" => VECTOR,
            "chamfer" | "radius_bottom" | "radius_top" | "height" | "radius"
            | "cylinder_height" | "major_radius" | "minor_radius" | "top_chamfer"
            | "bottom_chamfer" | "angle_deg" | "gap" => Leaf(Float),
            "segments" | "segments_u" | "segments_v" | "major_segments" | "minor_segments" => {
                Leaf(U32)
            }
            "count" => Leaf(Usize),
            "source" | "material" | "tag" | "operation" | "left" | "right" | "engine"
            | "target" | "child" | "logical_ref" | "node_filter" => Leaf(Text),
            "path" => Record(path),
            "deform" => Record(deform),
            "sections" => Array(&Record(section)),
            "closed" => Leaf(Bool),
            "width" | "thickness" | "scale_end" => F64,
            "resample_segments" => Leaf(U32),
            "profile" => Record(profile),
            "points_rz" => POINTS,
            "transform" => Record(transform),
            "selector" if self.edge_selector => Shape::EdgeSelector,
            "selector" | "open_faces" => Shape::Selector,
            "assertion" => Shape::Assertion,
            "sockets" => Array(&SOCKET),
            "children" => Array(&PLACEMENT),
            "target_socket" | "child_socket" => Shape::SocketRef,
            _ => Literal,
        }
    }
}

impl Shape {
    pub(super) fn field(self, key: &str) -> Shape {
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

    pub(super) fn scalar(self, value: &Value) -> Option<Scalar> {
        match self {
            Self::Scalar(scalar) => Some(scalar),
            // Externally tagged enums may have scalar unit variants. Their tag objects
            // remain structural unless they contain a template directive.
            Self::Selector | Self::EdgeSelector | Self::Assertion
                if value
                    .as_object()
                    .is_some_and(|o| o.keys().any(|k| k.starts_with('$'))) =>
            {
                Some(Text)
            }
            _ => None,
        }
    }
}
