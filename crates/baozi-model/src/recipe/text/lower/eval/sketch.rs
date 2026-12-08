use serde::Deserialize;

use super::*;
use crate::profile::{OffsetJoin, Profile2D, ProfileSet2D};
use crate::recipe::text::math;

pub(super) fn normalize_literal(
    value: &Json,
    span: TextSpan,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Json, TextError> {
    let profile = decode_profile(value, ledger, span)?
        .normalize_with_ledger(ledger, control)
        .map_err(|error| TextError::at(error, span))?;
    encode_profile(&profile, ledger, span)
}

pub(super) fn eval(
    name: &str,
    arguments: &[Typed],
    span: TextSpan,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<Typed>, TextError> {
    let args = Args { arguments, span };
    let sketch = match name {
        "rect" => {
            Profile2D::rect_with_ledger(args.number(0)?, args.number(1)?, ledger).map(Into::into)
        }
        "rounded_rect" => {
            let radii = match args.value(2)? {
                Val::Array(radii) => numbers(radii, span)?,
                value => [number(value, span)?; 4],
            };
            Profile2D::rounded_rect_corners(
                args.number(0)?,
                args.number(1)?,
                radii,
                args.count_or(3, 8)?,
                ledger,
            )
            .map(Into::into)
        }
        "circle" => Profile2D::circle_with_ledger(args.number(0)?, args.count_or(1, 32)?, ledger)
            .map(Into::into),
        "slot" => Profile2D::slot(
            args.number(0)?,
            args.number(1)?,
            args.count_or(2, 16)?,
            ledger,
        )
        .map(Into::into),
        "regular_polygon" => {
            Profile2D::regular_polygon_with_ledger(args.number(1)?, args.count(0)?, ledger)
                .map(Into::into)
        }
        "annulus" => Profile2D::annulus(
            args.number(0)?,
            args.number(1)?,
            args.count_or(2, 32)?,
            ledger,
        )
        .map(Into::into),
        "trapezoid" => {
            Profile2D::trapezoid(args.number(0)?, args.number(1)?, args.number(2)?, ledger)
                .map(Into::into)
        }
        "polygon_rounded" => {
            let points = args.polygon_points(ledger)?;
            Profile2D::polygon_rounded(&points, args.count_or(1, 8)?, ledger).map(Into::into)
        }
        "translate_2d" => {
            let step = if arguments.len() == 2 {
                args.vector(1)?
            } else {
                [args.number(1)?, args.number(2)?]
            };
            map_regions(args.profile(ledger)?, ledger, |profile, ledger| {
                profile.translate_2d(step, ledger)
            })
        }
        "rotate_2d" => {
            let angle = args.number(1)?;
            map_regions(args.profile(ledger)?, ledger, |profile, ledger| {
                profile.rotate_2d(angle, ledger)
            })
        }
        "scale_2d" => {
            let sx = args.number(1)?;
            let sy = if arguments.len() == 2 {
                sx
            } else {
                args.number(2)?
            };
            map_regions(args.profile(ledger)?, ledger, |profile, ledger| {
                profile.scale_2d([sx, sy], ledger)
            })
        }
        "pattern_linear_2d" => Profile2D::pattern_linear_2d(
            &args.profile(ledger)?.regions,
            args.count(1)?,
            args.vector(2)?,
            ledger,
        ),
        "pattern_polar_2d" => {
            let degrees = if arguments.len() == 2 {
                360.0
            } else {
                args.number(2)?
            };
            Profile2D::pattern_polar_2d(
                &args.profile(ledger)?.regions,
                args.count(1)?,
                degrees,
                ledger,
            )
        }
        "union_2d" | "difference_2d" | "intersect_2d" => {
            let operands = args.operands(ledger)?;
            match (name, operands.as_slice()) {
                ("union_2d", _) => ProfileSet2D::union_2d(&operands, ledger),
                ("intersect_2d", _) => ProfileSet2D::intersect_2d(&operands, ledger),
                (_, [base, cutters @ ..]) => base.difference_2d(cutters, ledger),
                _ => Err(invalid_profile(
                    "difference_2d requires a base and at least one cutter",
                )),
            }
        }
        "offset_2d" => {
            let join = if arguments.len() == 2 {
                OffsetJoin::default()
            } else {
                offset_join(args.value(2)?, span)?
            };
            args.profile(ledger)?
                .offset_2d(args.number(1)?, join, ledger)
        }
        "fillet_corners_2d" => {
            let radius = args.number(1)?;
            let segments = args.count_or(2, 8)?;
            map_regions(args.profile(ledger)?, ledger, |profile, ledger| {
                profile.fillet_corners_2d(radius, segments, ledger)
            })
        }
        _ => return Ok(None),
    }
    .map_err(|error| TextError::at(error, span))?;
    control
        .check()
        .map_err(|error| TextError::at(error, span))?;
    let value = match sketch.regions.as_slice() {
        [profile] => encode_profile(profile, ledger, span)?,
        regions => {
            ledger.charge_buffer(regions.len(), size_of::<Json>())?;
            Json::Array(
                regions
                    .iter()
                    .map(|profile| encode_profile(profile, ledger, span))
                    .collect::<Result<_, _>>()?,
            )
        }
    };
    Ok(Some(Typed {
        ty: Ty::Profile,
        value: Val::Profile(value),
    }))
}

struct Args<'a> {
    arguments: &'a [Typed],
    span: TextSpan,
}

impl Args<'_> {
    fn value(&self, index: usize) -> Result<&Val, TextError> {
        self.arguments
            .get(index)
            .map(|arg| &arg.value)
            .ok_or_else(|| {
                TextError::coded("bzi.invalid_arity", self.span, "missing sketch argument")
            })
    }

    fn number(&self, index: usize) -> Result<f64, TextError> {
        number(self.value(index)?, self.span)
    }

    fn vector(&self, index: usize) -> Result<[f64; 2], TextError> {
        let Val::Array(values) = self.value(index)? else {
            return Err(TextError::invalid(self.span, "expected an XY vector"));
        };
        numbers(values, self.span)
    }

    fn count(&self, index: usize) -> Result<u32, TextError> {
        match self.value(index)? {
            Val::Int(count) => u32::try_from(*count).ok(),
            Val::Uint(count) => u32::try_from(*count).ok(),
            _ => None,
        }
        .ok_or_else(|| {
            TextError::coded(
                "bzi.invalid_count",
                self.span,
                "sketch count must fit in an unsigned 32-bit integer",
            )
        })
    }

    fn count_or(&self, index: usize, default: u32) -> Result<u32, TextError> {
        if self.arguments.len() > index {
            self.count(index)
        } else {
            Ok(default)
        }
    }

    fn polygon_points(&self, ledger: &mut ModelLedger) -> Result<Vec<[f64; 3]>, TextError> {
        let Val::Array(points) = self.value(0)? else {
            return Err(TextError::invalid(
                self.span,
                "expected a list of polygon points",
            ));
        };
        check_limit(
            points.len(),
            ledger.budget().max_profile_points,
            "sketch points",
        )
        .map_err(|error| TextError::at(error, self.span))?;
        ledger.charge_buffer(points.len(), size_of::<[f64; 3]>())?;
        points
            .iter()
            .map(|point| {
                let values = match point {
                    Val::Array(values) => values.as_slice(),
                    _ => &[],
                };
                match values {
                    [x, y] => Ok([number(x, self.span)?, number(y, self.span)?, 0.0]),
                    [_, _, _] => numbers(values, self.span),
                    _ => Err(TextError::invalid(
                        self.span,
                        "each polygon point needs two coordinates and an optional radius",
                    )),
                }
            })
            .collect()
    }

    fn profile(&self, ledger: &mut ModelLedger) -> Result<ProfileSet2D, TextError> {
        decode_sketch(self.value(0)?, ledger, self.span)
    }

    fn operands(&self, ledger: &mut ModelLedger) -> Result<Vec<ProfileSet2D>, TextError> {
        let (prefix, list) = match self.arguments {
            [
                Typed {
                    value: Val::Array(items),
                    ..
                },
            ] => (&[][..], items.as_slice()),
            [
                base,
                Typed {
                    value: Val::Array(items),
                    ..
                },
            ] => (std::slice::from_ref(base), items.as_slice()),
            _ => (self.arguments, &[][..]),
        };
        ledger.charge_buffer(prefix.len() + list.len(), size_of::<ProfileSet2D>())?;
        prefix
            .iter()
            .map(|arg| &arg.value)
            .chain(list)
            .map(|value| decode_sketch(value, ledger, self.span))
            .collect()
    }
}

fn map_regions(
    mut sketch: ProfileSet2D,
    ledger: &mut ModelLedger,
    operation: impl Fn(&Profile2D, &mut ModelLedger) -> Result<Profile2D, ModelError>,
) -> Result<ProfileSet2D, ModelError> {
    for region in &mut sketch.regions {
        *region = operation(region, ledger)?;
    }
    Ok(sketch)
}

fn number(value: &Val, span: TextSpan) -> Result<f64, TextError> {
    match value {
        Val::Number(value) => math::finite(*value),
        Val::Int(value) => math::exact_i64_to_f64(*value),
        Val::Uint(value) => math::exact_u64_to_f64(*value),
        _ => return Err(TextError::invalid(span, "expected a number")),
    }
    .map_err(|error| typed_error(span, error.into()))
}

fn numbers<const N: usize>(values: &[Val], span: TextSpan) -> Result<[f64; N], TextError> {
    let values: &[Val; N] = values
        .try_into()
        .map_err(|_| TextError::invalid(span, format!("expected {N} numeric elements")))?;
    let mut output = [0.0; N];
    for (out, value) in output.iter_mut().zip(values) {
        *out = number(value, span)?;
    }
    Ok(output)
}

fn offset_join(value: &Val, span: TextSpan) -> Result<OffsetJoin, TextError> {
    let Val::String(value) = value else {
        return Err(TextError::invalid(
            span,
            "expected a string for the offset join",
        ));
    };
    match value.as_str() {
        "miter" => Ok(OffsetJoin::Miter),
        "round" => Ok(OffsetJoin::Round),
        "chamfer" => Ok(OffsetJoin::Chamfer),
        _ => Err(TextError::invalid(
            span,
            "offset join must be \"round\", \"miter\", or \"chamfer\"",
        )),
    }
}

fn decode_sketch(
    value: &Val,
    ledger: &mut ModelLedger,
    span: TextSpan,
) -> Result<ProfileSet2D, TextError> {
    let Val::Profile(value) = value else {
        return Err(TextError::invalid(span, "expected a sketch profile"));
    };
    let regions = value
        .as_array()
        .map_or_else(|| std::slice::from_ref(value), Vec::as_slice);
    ledger.charge_buffer(regions.len(), size_of::<Profile2D>())?;
    Ok(ProfileSet2D {
        regions: regions
            .iter()
            .map(|value| decode_profile(value, ledger, span))
            .collect::<Result<_, _>>()?,
    })
}

fn decode_profile(
    value: &Json,
    ledger: &mut ModelLedger,
    span: TextSpan,
) -> Result<Profile2D, TextError> {
    let outer = value.get("outer").and_then(Json::as_array);
    let holes = value
        .get("holes")
        .and_then(Json::as_array)
        .map_or(&[] as &[_], Vec::as_slice);
    let count = holes
        .iter()
        .filter_map(Json::as_array)
        .try_fold(outer.map_or(0, Vec::len), |sum, ring| {
            sum.checked_add(ring.len()).ok_or_else(overflow)
        })?;
    check_limit(count, ledger.budget().max_profile_points, "sketch points")
        .map_err(|error| TextError::at(error, span))?;
    ledger.charge_buffer(count, size_of::<[f64; 2]>())?;
    ledger.charge_buffer(holes.len(), size_of::<Vec<[f64; 2]>>())?;
    Profile2D::deserialize(value)
        .map_err(|error| TextError::at(invalid_profile(error.to_string()), span))
}

fn encode_profile(
    profile: &Profile2D,
    ledger: &mut ModelLedger,
    span: TextSpan,
) -> Result<Json, TextError> {
    let points = profile.point_count()?;
    // Each point is an array and two coordinate values in the lowered Recipe record.
    ledger.charge_buffer(points, 3 * size_of::<Json>())?;
    ledger.charge_buffer(profile.holes.len() + 3, size_of::<Json>())?;
    for key in ["outer", "holes"] {
        charge_map_entry::<String, Json>(ledger)?;
        ledger.charge_memory(key.len())?;
    }
    serde_json::to_value(profile)
        .map_err(|error| TextError::at(invalid_profile(error.to_string()), span))
}

fn invalid_profile(message: impl Into<String>) -> ModelError {
    ModelError::new(ModelErrorKind::InvalidProfile, message)
}
