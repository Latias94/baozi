use baozi_core::{Axis, FrontFaceWinding, Handedness, SceneSpace, UvOrigin};
use baozi_import::{ImportContext, ImportError};

use crate::{document::Document, properties::PropertySet};

const DEFAULT: SceneSpace = SceneSpace {
    unit_scale_to_meters: Some(0.01),
    uv_origin: Some(UvOrigin::BottomLeft),
    ..SceneSpace::GLTF
};

pub(crate) fn read(
    doc: &Document<'_, '_>,
    context: &mut ImportContext<'_>,
) -> Result<SceneSpace, ImportError> {
    let Some(settings) = doc.root("GlobalSettings") else {
        return Ok(DEFAULT);
    };
    let props = PropertySet::new(settings, doc.template("GlobalSettings", None));
    let unit = props.number("UnitScaleFactor")?.unwrap_or(1.0) * 0.01;
    let mut space = DEFAULT;
    if unit.is_finite() && unit > 0.0 {
        space.unit_scale_to_meters = Some(unit);
    } else {
        context.recover(
            "fbx.unit_scale",
            "FBX UnitScaleFactor must be positive and finite",
            None,
        )?;
    }

    let right = axis(props, "CoordAxis", "CoordAxisSign", 0)?;
    let up = axis(props, "UpAxis", "UpAxisSign", 1)?;
    let front = axis(props, "FrontAxis", "FrontAxisSign", 2)?;
    if let (Some(right), Some(up), Some(front)) = (right, up, front)
        && right.is_orthogonal_to(up)
        && right.is_orthogonal_to(front)
        && up.is_orthogonal_to(front)
    {
        let left = up.as_vec3().cross(front.as_vec3()).dot(right.as_vec3()) < 0.0;
        space.handedness = Some(if left {
            Handedness::LeftHanded
        } else {
            Handedness::RightHanded
        });
        // FBX's polygon order follows its Cartesian cross product. Match the declared basis
        // before a reflection to another space can change which side is front-facing.
        space.front_face_winding = Some(if left {
            FrontFaceWinding::Clockwise
        } else {
            FrontFaceWinding::CounterClockwise
        });
        space.up_axis = Some(up);
        space.front_axis = Some(front);
    } else {
        context.recover(
            "fbx.axes",
            "FBX axis settings do not describe an orthogonal signed basis",
            None,
        )?;
    }
    Ok(space)
}

fn axis(
    props: PropertySet<'_, '_>,
    key: &str,
    sign: &str,
    default: i64,
) -> Result<Option<Axis>, ImportError> {
    Ok(
        match (
            props.integer(key)?.unwrap_or(default),
            props.integer(sign)?.unwrap_or(1),
        ) {
            (0, 1) => Some(Axis::PosX),
            (0, -1) => Some(Axis::NegX),
            (1, 1) => Some(Axis::PosY),
            (1, -1) => Some(Axis::NegY),
            (2, 1) => Some(Axis::PosZ),
            (2, -1) => Some(Axis::NegZ),
            _ => None,
        },
    )
}
