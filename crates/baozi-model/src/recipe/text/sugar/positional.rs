use crate::recipe::metadata::{Discriminator, FieldShape};
use crate::recipe::text::parser::{Form, Value};

use super::{PLAIN, Record, Rule, bzi_node_op, bzi_record, positional_node_name};

mod keywords;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::recipe::text) enum PositionalArg {
    Field(&'static str),
    Element(&'static str, usize),
    Socket(&'static str),
}

impl PositionalArg {
    pub(in crate::recipe::text) fn key(self) -> &'static str {
        match self {
            Self::Field(key) | Self::Element(key, _) | Self::Socket(key) => key,
        }
    }

    pub(in crate::recipe::text) fn rule(self, record: Record, variant: Option<&str>) -> Rule {
        let rule = Rule::Record(record).field_with_sibling(self.key(), variant, |_| None);
        match self {
            Self::Element(_, index) => rule.element_at(index).unwrap_or(PLAIN),
            _ => rule,
        }
    }

    pub(in crate::recipe::text) fn implicit_named_rule(
        self,
        record: Record,
        variant: Option<&str>,
    ) -> Option<Rule> {
        matches!(self, Self::Socket(_)).then(|| {
            self.rule(record, variant)
                .field_with_sibling("named", None, |_| None)
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::recipe::text) struct PositionalLayout {
    args: &'static [PositionalArg],
    pub(in crate::recipe::text) copy_first_to: Option<&'static str>,
    requires_pipe: bool,
}

impl PositionalLayout {
    pub(in crate::recipe::text) fn arguments(
        self,
        pipe_key: Option<&str>,
    ) -> Option<&'static [PositionalArg]> {
        let Some(key) = pipe_key else {
            return (!self.requires_pipe).then_some(self.args);
        };
        let (first, tail) = self.args.split_first()?;
        matches!(first, Field(field) if *field == key).then_some(tail)
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::recipe::text) struct NamedCall {
    // A record-valued external variant uses its payload's fields.
    pub(in crate::recipe::text) record: Record,
    pub(in crate::recipe::text) variant: &'static str,
    pub(in crate::recipe::text) layouts: &'static [PositionalLayout],
}

impl NamedCall {
    pub(in crate::recipe::text) fn layout(
        self,
        arity: usize,
        pipe_key: Option<&str>,
    ) -> Option<(PositionalLayout, &'static [PositionalArg])> {
        self.layouts.iter().find_map(|&layout| {
            let args = layout.arguments(pipe_key)?;
            (args.len() == arity).then_some((layout, args))
        })
    }
}

use PositionalArg::{Element, Field, Socket};

macro_rules! args {
    ($($arg:expr),* $(,)?) => {
        PositionalLayout {
            args: &[$($arg),*],
            copy_first_to: None,
            requires_pipe: false,
        }
    };
}

macro_rules! layouts {
    ($name:expr, $($variant:literal => $layouts:expr),+ $(,)?) => {
        match $name {
            $($variant => ($variant, $layouts),)+
            _ => (bzi_node_op($name)?.name, &[]),
        }
    };
}

pub(in crate::recipe::text) fn profile_pipe_field(name: &str) -> Option<&'static str> {
    match name {
        "extrude" => Some("profile"),
        "revolve" => Some("points_rz"),
        _ => None,
    }
}

pub(in crate::recipe::text) fn unsupported_profile_pipe(name: &str) -> &'static str {
    if super::pipe_input(name).is_some() || super::boolean_shortcut(name).is_some() {
        "this operation expects a 3D shape. Extrude or revolve the 2D profile first"
    } else {
        "this stage cannot receive a piped profile"
    }
}

pub(in crate::recipe::text) fn positional_group(name: &str, args: &[Value]) -> bool {
    name == "group"
        && args
            .first()
            .is_some_and(|value| !matches!(value.kind, Form::NamedArg(..)))
}

pub(in crate::recipe::text) fn node_layouts(name: &str) -> Option<NamedCall> {
    let name = positional_node_name(name);
    let (variant, layouts): (_, &'static [PositionalLayout]) = layouts! {
        name,
        "box" => &[
            args![Field("size")],
            args![Element("size", 0), Element("size", 1), Element("size", 2)],
        ],
        "chamfered_box" => &[
            args![Field("size"), Field("chamfer")],
            args![Element("size", 0), Element("size", 1), Element("size", 2), Field("chamfer")],
        ],
        "cylinder" => &[
            PositionalLayout {
                args: &[Field("radius_bottom"), Field("height"), Field("segments")],
                copy_first_to: Some("radius_top"),
                requires_pipe: false,
            },
            args![Field("radius_bottom"), Field("radius_top"), Field("height"), Field("segments")],
        ],
        "cone" => &[args![Field("radius"), Field("height"), Field("segments")]],
        "sphere" => &[args![Field("radius"), Field("segments_u"), Field("segments_v")]],
        "capsule" => &[args![
            Field("radius"),
            Field("cylinder_height"),
            Field("segments_u"),
            Field("segments_v"),
        ]],
        "torus" => &[args![
            Field("major_radius"),
            Field("minor_radius"),
            Field("major_segments"),
            Field("minor_segments"),
        ]],
        "extrude" => &[
            args![Field("profile"), Field("height")],
            args![Field("profile"), Field("height"), Field("top_chamfer")],
            args![Field("profile"), Field("height"), Field("top_chamfer"), Field("bottom_chamfer")],
        ],
        "revolve" => &[args![Field("points_rz"), Field("segments")]],
        "transform" => &[args![Field("source"), Field("transform")]],
        "external_part" => &[args![Field("logical_ref")]],
        "external_solid" => &[args![Field("logical_ref")]],
        "bevel_edges" => &[
            args![Field("source"), Field("selector"), Field("width")],
            args![Field("source"), Field("selector"), Field("width"), Field("segments")],
            args![Field("source"), Field("selector"), Field("width"), Field("segments"), Field("assertion")],
        ],
        "inset_faces" => &[
            args![Field("source"), Field("selector"), Field("distance")],
            args![Field("source"), Field("selector"), Field("distance"), Field("depth")],
            args![
                Field("source"), Field("selector"), Field("distance"), Field("depth"),
                Field("individual"),
            ],
            args![
                Field("source"), Field("selector"), Field("distance"), Field("depth"),
                Field("individual"), Field("assertion"),
            ],
        ],
        "extrude_faces" => &[
            args![Field("source"), Field("selector"), Field("distance")],
            args![Field("source"), Field("selector"), Field("distance"), Field("scale")],
            args![
                Field("source"), Field("selector"), Field("distance"), Field("scale"),
                Field("individual"),
            ],
            args![
                Field("source"), Field("selector"), Field("distance"), Field("scale"),
                Field("individual"), Field("assertion"),
            ],
        ],
        "face_feature" => &[
            args![Field("source"), Field("selector"), Field("operation")],
            args![Field("source"), Field("selector"), Field("operation"), Field("assertion")],
            args![Field("source"), Field("selector"), Field("operation"), Field("assertion"), Field("tag")],
        ],
        "array_linear" => &[args![Field("source"), Field("count"), Field("step")]],
        "array_radial" => &[
            args![Field("source"), Field("count"), Field("axis")],
            args![Field("source"), Field("count"), Field("axis"), Field("angle_deg")],
        ],
        "shell" => &[
            args![Field("source"), Field("thickness")],
            args![Field("source"), Field("thickness"), Field("direction")],
            args![Field("source"), Field("thickness"), Field("direction"), Field("open_faces")],
            args![
                Field("source"), Field("thickness"), Field("direction"), Field("open_faces"),
                Field("assertion"),
            ],
        ],
        "align" => &[args![Field("source"), Field("target")]],
        "paint_material" => &[
            args![Field("source"), Field("selector"), Field("material")],
            args![Field("source"), Field("selector"), Field("material"), Field("assertion")],
        ],
        "tag_faces" => &[
            args![Field("source"), Field("selector"), Field("tag")],
            args![Field("source"), Field("selector"), Field("tag"), Field("assertion")],
        ],
        "as_origin" => &[args![Field("source"), Field("origin")]],
        "frame" => &[args![Field("origin"), Field("normal"), Field("up")]],
        "face_frame" => &[
            args![Field("source"), Field("selector")],
            args![Field("source"), Field("selector"), Field("up")],
        ],
        "socket_frame" => &[args![Field("source"), Field("socket")]],
        "translate_frame" => &[
            args![Field("base"), Field("translate_local")],
            args![Field("base"), Element("translate_local", 0), Element("translate_local", 1), Element("translate_local", 2)],
        ],
        "rotate_frame" => &[args![Field("base"), Field("rotate_z_deg")]],
        "cut_on" => &[args![Field("source"), Field("frame"), Field("profile"), Field("depth")]],
        "boss_on" => &[args![Field("source"), Field("frame"), Field("profile"), Field("height")]],
        "socket_frames" => &[args![Field("source"), Field("sockets")]],
        "auto_uv" => &[
            args![Field("source")],
            args![Field("source"), Field("angle_threshold_deg")],
            args![Field("source"), Field("angle_threshold_deg"), Field("resolution")],
            args![Field("source"), Field("angle_threshold_deg"), Field("resolution"), Field("gutter_px")],
        ],
        "bake_surface_maps" => &[
            args![Field("source")],
            args![Field("source"), Field("resolution")],
            args![Field("source"), Field("resolution"), Field("gutter_px")],
            args![Field("source"), Field("resolution"), Field("gutter_px"), Field("edge_wear")],
            args![Field("source"), Field("resolution"), Field("gutter_px"), Field("edge_wear"), Field("cavity_ao")],
            args![Field("source"), Field("resolution"), Field("gutter_px"), Field("edge_wear"), Field("cavity_ao"), Field("micro_roughness_noise")],
        ],
        "project_decal" => &[
            args![Field("source")],
            args![Field("source"), Field("face_selector"), Field("projection"), Field("pattern")],
            args![Field("source"), Field("face_selector"), Field("projection"), Field("pattern"), Field("resolution")],
            args![Field("source"), Field("face_selector"), Field("projection"), Field("pattern"), Field("resolution"), Field("gutter_px")],
        ],
        "mirror" => &[args![Field("source"), Field("axis")]],
        "collision_proxy" => &[args![Field("source"), Field("kind")]],
        "place_on_top" => &[
            PositionalLayout {
                requires_pipe: true,
                ..args![Field("target"), Field("child")]
            },
            PositionalLayout {
                requires_pipe: true,
                ..args![Field("target"), Field("child"), Field("gap")]
            },
        ],
    };
    Some(NamedCall {
        record: Record::Node,
        variant,
        layouts,
    })
}

pub(in crate::recipe::text) fn value_layouts(record: Record, name: &str) -> Option<NamedCall> {
    let (record, variant, layouts): (_, _, &'static [PositionalLayout]) = match (record, name) {
        (Record::FaceFeatureOp, "cut_extrude") => (
            record,
            "cut_extrude",
            &[args![Field("profile"), Field("depth")]],
        ),
        (Record::FaceFeatureOp, "boss_extrude") => (
            record,
            "boss_extrude",
            &[args![Field("profile"), Field("height")]],
        ),
        (Record::CollisionProxyKind, "convex_hull") => (
            Record::ConvexHull,
            "convex_hull",
            &[args![], args![Field("max_vertices")]],
        ),
        (Record::CollisionProxyKind, "convex_decomposition") => (
            Record::ConvexDecomposition,
            "convex_decomposition",
            &[args![
                Field("max_hulls"),
                Field("max_concavity"),
                Field("resolution")
            ]],
        ),
        (Record::Attach, "on_top") => (record, "on_top", &[args![], args![Field("gap")]]),
        (Record::Attach, "socket") => (
            record,
            "socket",
            &[
                args![Socket("parent_socket"), Socket("child_socket")],
                args![
                    Socket("parent_socket"),
                    Socket("child_socket"),
                    Field("gap")
                ],
            ],
        ),
        (Record::SocketRef, "named") => (record, "named", &[args![Field("named")]]),
        (Record::SocketRef, "anchor") => (record, "anchor", &[args![Field("anchor")]]),
        (Record::FaceSelector, "from" | "from_part") => {
            (record, "from_part", &[args![Field("from_part")]])
        }
        (Record::FaceSelector, "tag") => (record, "tag", &[args![Field("tag")]]),
        (Record::FaceSelector, "in_box") => (
            Record::SelectorBox,
            "in_box",
            &[args![Field("min"), Field("max")]],
        ),
        (Record::FaceSelector, "facing") => (
            Record::SelectorFacing,
            "facing",
            &[args![Field("dir"), Field("angle_tol_deg")]],
        ),
        (Record::EdgeSelector, "tag") => {
            (Record::SelectorFaceTag, "face_tag", &[args![Field("tag")]])
        }
        (Record::EdgeSelector, "on_seam" | "boolean_seam_between") => (
            Record::SelectorOnSeam,
            "on_seam",
            &[args![Field("a"), Field("b")]],
        ),
        (Record::Path, "arc_path") => (
            record,
            "arc",
            &[
                args![
                    Field("center"),
                    Field("radius"),
                    Field("normal"),
                    Field("start_dir"),
                    Field("angle_deg"),
                    Field("segments")
                ],
                args![
                    Field("center"),
                    Field("radius"),
                    Field("normal"),
                    Field("start_dir"),
                    Field("angle_deg"),
                    Field("segments"),
                    Field("up_hint")
                ],
                args![
                    Field("center"),
                    Field("radius"),
                    Field("normal"),
                    Field("start_dir"),
                    Field("angle_deg"),
                    Field("segments"),
                    Field("up_hint"),
                    Field("twist_deg")
                ],
            ],
        ),
        (Record::Path, "cubic_bezier") => (
            record,
            "cubic_bezier",
            &[
                args![
                    Field("p0"),
                    Field("p1"),
                    Field("p2"),
                    Field("p3"),
                    Field("segments")
                ],
                args![
                    Field("p0"),
                    Field("p1"),
                    Field("p2"),
                    Field("p3"),
                    Field("segments"),
                    Field("up_hint")
                ],
                args![
                    Field("p0"),
                    Field("p1"),
                    Field("p2"),
                    Field("p3"),
                    Field("segments"),
                    Field("up_hint"),
                    Field("twist_deg")
                ],
            ],
        ),
        (Record::Path, "catmull_rom") => (
            record,
            "catmull_rom",
            &[
                args![Field("control_points"), Field("segments_per_span")],
                args![
                    Field("control_points"),
                    Field("closed"),
                    Field("segments_per_span")
                ],
                args![
                    Field("control_points"),
                    Field("closed"),
                    Field("segments_per_span"),
                    Field("up_hint")
                ],
                args![
                    Field("control_points"),
                    Field("closed"),
                    Field("segments_per_span"),
                    Field("up_hint"),
                    Field("twist_deg")
                ],
            ],
        ),
        (Record::Path, "polyline_3d") => (
            record,
            "polyline_3d",
            &[
                args![Field("points"), Field("bend_radius_m")],
                args![
                    Field("points"),
                    Field("bend_radius_m"),
                    Field("segments_per_bend")
                ],
                args![
                    Field("points"),
                    Field("bend_radius_m"),
                    Field("segments_per_bend"),
                    Field("closed")
                ],
                args![
                    Field("points"),
                    Field("bend_radius_m"),
                    Field("segments_per_bend"),
                    Field("closed"),
                    Field("up_hint")
                ],
                args![
                    Field("points"),
                    Field("bend_radius_m"),
                    Field("segments_per_bend"),
                    Field("closed"),
                    Field("up_hint"),
                    Field("twist_deg")
                ],
            ],
        ),
        _ => return keyword_value_layout(record, name),
    };
    Some(NamedCall {
        record,
        variant,
        layouts,
    })
}

fn keyword_value_layout(record: Record, name: &str) -> Option<NamedCall> {
    let descriptor = bzi_record(record);
    let (record, variant) = match descriptor.discriminator {
        Discriminator::Internal(_) => (record, descriptor.variant(name)?.name),
        Discriminator::External => {
            let variant = descriptor.variant(name)?.name;
            let FieldShape::Record(payload) = descriptor.field(Some(variant), variant)?.slot.shape
            else {
                return None;
            };
            (payload, variant)
        }
        Discriminator::None => {
            let tag = super::record_literal_tag(record)?;
            if name != tag
                || !matches!(
                    record,
                    Record::CavityAo | Record::RigidBody | Record::Transform
                )
            {
                return None;
            }
            (record, tag)
        }
    };
    Some(NamedCall {
        record,
        variant,
        layouts: &[],
    })
}
