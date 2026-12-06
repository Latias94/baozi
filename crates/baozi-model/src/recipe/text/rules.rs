//! The physical units accepted by fields of each Recipe v1 record.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Dimension {
    #[default]
    Other,
    Length,
    Angle,
}

#[derive(Clone, Copy)]
pub(super) enum Rule {
    Value(Dimension),
    Array(&'static Self),
    Record(Record),
}

use Dimension::{Angle, Length, Other};
use Rule::{Array, Record as Fields, Value};

pub(super) const PLAIN: Rule = Value(Other);
const METERS: Rule = Value(Length);
const DEGREES: Rule = Value(Angle);
const LENGTH_VECTOR: Rule = Array(&METERS);
const LENGTH_POINTS: Rule = Array(&LENGTH_VECTOR);
const ANGLE_VECTOR: Rule = Array(&DEGREES);
const PLACEMENT: Rule = Fields(Record::Placement);

#[derive(Clone, Copy)]
pub(super) enum Record {
    Node,
    Placement,
    Transform,
    Profile,
    Path,
    LoftSection,
    Deform,
    FaceSelector,
    EdgeSelector,
    SelectorBox,
    SelectorFacing,
    Crease,
    Assertion,
    SocketDef,
    SocketRef,
    Attach,
    Cleanup,
    Texture,
    TextureSlot,
    HeightSource,
    Material,
    AlphaMode,
    Skeleton,
    Joint,
    Skin,
    Weights,
    WeightStop,
    Animation,
    TrackValues,
    AxisAngle,
    Euler,
    Motion,
    Channel,
    Parameter(Dimension),
}

impl Rule {
    pub(super) fn dimension(self) -> Dimension {
        match self {
            Self::Value(dimension) => dimension,
            _ => Other,
        }
    }

    pub(super) fn element(self) -> Self {
        match self {
            Self::Array(item) => *item,
            _ => PLAIN,
        }
    }

    pub(super) fn field(self, key: &str, op: &str, amplitude: Dimension) -> Self {
        match self {
            Self::Record(record) => record.field(key, op, amplitude),
            _ => PLAIN,
        }
    }
}

impl Record {
    pub(super) fn for_collection(collection: &str) -> Rule {
        Fields(match collection {
            "defs" => Self::Node,
            "roots" => Self::Placement,
            "materials" => Self::Material,
            "textures" => Self::Texture,
            "skeletons" => Self::Skeleton,
            "animations" => Self::Animation,
            "motions" => Self::Motion,
            _ => return PLAIN,
        })
    }

    pub(super) fn tag(self) -> Option<&'static str> {
        match self {
            Self::Node => Some("op"),
            Self::Cleanup => Some("step"),
            Self::AlphaMode => Some("mode"),
            Self::Texture
            | Self::HeightSource
            | Self::Deform
            | Self::Attach
            | Self::Weights
            | Self::Motion
            | Self::Channel => Some("kind"),
            _ => None,
        }
    }

    pub(super) fn external_tag(self) -> bool {
        matches!(
            self,
            Self::FaceSelector
                | Self::EdgeSelector
                | Self::SocketRef
                | Self::Assertion
                | Self::TrackValues
        )
    }

    fn field(self, key: &str, op: &str, amplitude: Dimension) -> Rule {
        use Record as R;
        match (self, key) {
            (R::Node, _) => node_field(op, key),
            (R::Placement, "children") => Array(&PLACEMENT),
            (R::Placement | R::LoftSection | R::Joint, "transform") => Fields(R::Transform),
            (R::Placement, "attach") => Fields(R::Attach),
            (R::Placement, "skin") => Fields(R::Skin),
            (R::Transform, "translate") => LENGTH_VECTOR,
            (R::Transform, "rotate_deg") => ANGLE_VECTOR,
            (R::Profile, "outer") | (R::Path, "points") => LENGTH_POINTS,
            (R::Profile, "holes") => Array(&LENGTH_POINTS),
            (R::Path, "twist_deg") | (R::Deform, "angle_deg") => DEGREES,
            (R::LoftSection, "profile") => Fields(R::Profile),
            (R::FaceSelector, "in_box") => Fields(R::SelectorBox),
            (R::FaceSelector, "facing") => Fields(R::SelectorFacing),
            (R::FaceSelector, "and" | "or") => Array(&Fields(R::FaceSelector)),
            (R::FaceSelector, "not") => Fields(R::FaceSelector),
            (R::EdgeSelector, "and" | "or") => Array(&Fields(R::EdgeSelector)),
            (R::EdgeSelector, "not") | (R::Crease, "selector") => Fields(R::EdgeSelector),
            (R::Crease, "assertion") => Fields(R::Assertion),
            (R::SelectorBox, "min" | "max") | (R::SocketDef, "origin") => LENGTH_VECTOR,
            (R::SelectorFacing, "angle_tol_deg") | (R::EdgeSelector, "dihedral_angle_gt") => {
                DEGREES
            }
            (R::Attach, "gap") => METERS,
            (R::Attach, "parent_socket" | "child_socket") => Fields(R::SocketRef),
            (R::Cleanup, "smooth_angle_deg") => DEGREES,
            (R::Texture, "height_source") => Fields(R::HeightSource),
            (R::TextureSlot, "rotation_deg") => DEGREES,
            (
                R::Material,
                "base_color_texture"
                | "metallic_roughness_texture"
                | "normal_texture"
                | "emissive_texture"
                | "occlusion_texture",
            ) => Fields(R::TextureSlot),
            (R::Material, "alpha_mode") => Fields(R::AlphaMode),
            (R::Skeleton, "joints") => Array(&Fields(R::Joint)),
            (R::Skin, "weights") => Fields(R::Weights),
            (R::Weights, "stops") => Array(&Fields(R::WeightStop)),
            (R::WeightStop, "coord") => METERS,
            (R::Animation, "values") => Fields(R::TrackValues),
            (R::TrackValues, "translation") => LENGTH_POINTS,
            (R::TrackValues, "axis_angle_deg") => Fields(R::AxisAngle),
            (R::TrackValues, "euler_deg") => Fields(R::Euler),
            (R::AxisAngle, "angles_deg") => ANGLE_VECTOR,
            (R::Euler, "values") => Array(&ANGLE_VECTOR),
            (R::Motion, "center") => LENGTH_VECTOR,
            (R::Motion, "start_angle_deg" | "angle_deg" | "max_step_deg" | "phase_deg") => DEGREES,
            (R::Motion, "channel") => Fields(R::Channel),
            (R::Motion, "amplitude") => Value(amplitude),
            (R::Parameter(dimension), "default" | "min" | "max") => Value(dimension),
            _ => PLAIN,
        }
    }
}

fn node_field(op: &str, key: &str) -> Rule {
    use Record as R;
    match (op, key) {
        ("box" | "chamfered_box", "size")
        | ("fit_bounds", "fit_box_m")
        | ("array_linear", "step") => LENGTH_VECTOR,
        ("chamfered_box", "chamfer")
        | ("cylinder", "radius_top" | "radius_bottom" | "height")
        | ("cone", "radius" | "height")
        | ("sphere", "radius")
        | ("capsule", "radius" | "cylinder_height")
        | ("torus", "major_radius" | "minor_radius")
        | ("extrude", "height" | "top_chamfer" | "bottom_chamfer")
        | ("shell", "thickness")
        | ("bevel_edges", "width")
        | ("place_on_top", "gap")
        | ("fit_bounds", "target_extent_m")
        | ("collision_proxy", "margin_m") => METERS,
        ("array_radial", "angle_deg") => DEGREES,
        ("extrude" | "sweep", "profile") => Fields(R::Profile),
        ("sweep", "path") => Fields(R::Path),
        ("revolve", "points_rz") => LENGTH_POINTS,
        ("loft", "sections") => Array(&Fields(R::LoftSection)),
        ("deform", "deform") => Fields(R::Deform),
        ("shell", "open_faces") | ("paint_material" | "tag_faces", "selector") => {
            Fields(R::FaceSelector)
        }
        ("bevel_edges", "selector") => Fields(R::EdgeSelector),
        ("subdivide", "creases") => Array(&Fields(R::Crease)),
        ("shell" | "paint_material" | "tag_faces" | "bevel_edges", "assertion") => {
            Fields(R::Assertion)
        }
        ("define_sockets", "sockets") => Array(&Fields(R::SocketDef)),
        ("attach_socket", "target_socket" | "child_socket") => Fields(R::SocketRef),
        ("transform", "transform") => Fields(R::Transform),
        ("group", "children") => Array(&PLACEMENT),
        ("condition_external", "steps") => Array(&Fields(R::Cleanup)),
        _ => PLAIN,
    }
}
