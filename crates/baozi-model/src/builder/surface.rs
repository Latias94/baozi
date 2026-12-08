use super::normalize_numbers;
use crate::error::ModelError;
use crate::recipe::{
    CavityAoSpec, DecalGradient, DecalPattern, DecalProjection, EdgeWearSpec, RoughnessNoiseSpec,
};

pub(super) fn normalize_bake(
    wear: Option<&mut EdgeWearSpec>,
    ao: Option<&mut CavityAoSpec>,
    roughness: Option<&mut RoughnessNoiseSpec>,
) -> Result<(), ModelError> {
    if let Some(wear) = wear {
        normalize_numbers(wear.wear_color.iter_mut().chain([
            &mut wear.wear_roughness,
            &mut wear.wear_metallic,
            &mut wear.intensity,
        ]))?;
        normalize_numbers([&mut wear.dihedral_threshold_deg, &mut wear.wear_width_m])?;
    }
    if let Some(ao) = ao {
        normalize_numbers([&mut ao.ao_darkening, &mut ao.ao_roughness_boost])?;
        normalize_numbers([&mut ao.max_distance_m])?;
    }
    if let Some(roughness) = roughness {
        normalize_numbers([&mut roughness.amplitude])?;
    }
    Ok(())
}

pub(super) fn normalize_projection(projection: &mut DecalProjection) -> Result<(), ModelError> {
    match projection {
        DecalProjection::Planar {
            origin,
            u_axis,
            v_axis,
            width_m,
            height_m,
            max_depth_m,
            ..
        } => normalize_numbers(origin.iter_mut().chain(u_axis).chain(v_axis).chain([
            width_m,
            height_m,
            max_depth_m,
        ])),
        DecalProjection::Cylindrical {
            axis_origin,
            axis_dir,
            zero_angle_dir,
            angular_span_deg,
            height_m,
            min_radius_m,
            max_radius_m,
            ..
        } => normalize_numbers(
            axis_origin
                .iter_mut()
                .chain(axis_dir)
                .chain(zero_angle_dir)
                .chain([angular_span_deg, height_m, min_radius_m, max_radius_m]),
        ),
    }
}

pub(super) fn normalize_pattern(pattern: &mut DecalPattern) -> Result<(), ModelError> {
    match pattern {
        DecalPattern::Text {
            color,
            background,
            stroke_width,
            ..
        } => normalize_numbers(
            color
                .iter_mut()
                .chain(background.iter_mut().flatten())
                .chain([stroke_width]),
        ),
        DecalPattern::CautionStripes {
            color_a,
            color_b,
            angle_deg,
            ..
        } => normalize_numbers(color_a.iter_mut().chain(color_b).chain([angle_deg])),
        DecalPattern::RadialDial {
            color,
            background,
            inner_radius,
            outer_radius,
            ..
        } => normalize_numbers(
            color
                .iter_mut()
                .chain(background.iter_mut().flatten())
                .chain([inner_radius, outer_radius]),
        ),
        DecalPattern::Badge {
            border_color,
            fill_color,
            text_color,
            ..
        } => normalize_numbers(border_color.iter_mut().chain(fill_color).chain(text_color)),
        DecalPattern::Polyline {
            points,
            color,
            stroke_width,
            ..
        } => normalize_numbers(
            points
                .iter_mut()
                .flatten()
                .chain(color)
                .chain([stroke_width]),
        ),
        DecalPattern::Sketch {
            profile,
            fill,
            gradient,
            stroke,
            stroke_width,
            background,
        } => {
            crate::recipe::normalize_profile(profile)?;
            normalize_numbers(
                fill.iter_mut()
                    .flatten()
                    .chain(stroke.iter_mut().flatten())
                    .chain(background.iter_mut().flatten())
                    .chain(stroke_width),
            )?;
            match gradient {
                Some(DecalGradient::Linear {
                    start,
                    end,
                    color_a,
                    color_b,
                }) => normalize_numbers(start.iter_mut().chain(end).chain(color_a).chain(color_b)),
                Some(DecalGradient::Radial {
                    center,
                    radius,
                    color_a,
                    color_b,
                }) => normalize_numbers(
                    center
                        .iter_mut()
                        .chain([radius])
                        .chain(color_a)
                        .chain(color_b),
                ),
                None => Ok(()),
            }
        }
        DecalPattern::Image { tint, .. } => normalize_numbers(tint),
        DecalPattern::Svg {
            tint, background, ..
        } => normalize_numbers(tint.iter_mut().chain(background.iter_mut().flatten())),
    }
}
