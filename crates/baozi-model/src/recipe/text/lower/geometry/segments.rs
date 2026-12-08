use super::*;
use crate::recipe::text::{math, units};

pub(in crate::recipe::text::lower) const DEFAULT_CHORD_TOL: f64 = 0.00005;

impl Lowerer<'_, '_> {
    pub(in crate::recipe::text::lower) fn configure_chord_tolerance(
        &mut self,
        items: &[Item<Statement>],
    ) -> Result<(), TextError> {
        let mut defined = false;
        for item in items {
            self.control.check()?;
            self.ledger.charge_work(1)?;
            let Item::Entry(Statement::ChordTolerance(value)) = item else {
                continue;
            };
            let invalid = || {
                TextError::coded(
                    "bzi.invalid_option",
                    value.span,
                    "chord_tol must be a finite, positive length literal",
                )
            };
            if defined {
                return Err(TextError::coded(
                    "bzi.duplicate_option",
                    value.span,
                    "duplicate `chord_tol` option",
                ));
            }
            let Form::Number { token, negative } = value.kind else {
                return Err(invalid());
            };
            self.check_unit(token, Dimension::Length)?;
            let tolerance = units::number(token.text(self.source), negative, self.ledger)
                .map_err(|error| TextError::at(error, token.span))?
                .as_f64()
                .filter(|tolerance| tolerance.is_finite() && *tolerance > 0.0)
                .ok_or_else(invalid)?;
            self.chord_tol = tolerance;
            defined = true;
        }
        Ok(())
    }

    pub(super) fn complete_segments(
        &mut self,
        json: &mut Json,
        id: usize,
        span: TextSpan,
    ) -> Result<(), TextError> {
        let node = json.as_object_mut().expect("geometry lowers to a record");
        let op = node.get("op").and_then(Json::as_str);
        let max = self.ledger.budget().max_segments;
        let count = |radius, turn| chord_segments(radius, self.chord_tol, turn, max, span);
        let number = |key| self.segment_number(node.get(key), span);
        let (first, second) = match op {
            Some("cylinder") if !node.contains_key("segments") => (
                Some((
                    "segments",
                    count(number("radius_bottom")?.max(number("radius_top")?), 1.0)?,
                )),
                None,
            ),
            Some("cone") if !node.contains_key("segments") => {
                (Some(("segments", count(number("radius")?, 1.0)?)), None)
            }
            Some("revolve") if !node.contains_key("segments") => (
                Some(("segments", count(self.revolve_radius(node, span)?, 1.0)?)),
                None,
            ),
            Some("sphere" | "capsule")
                if !node.contains_key("segments_u") || !node.contains_key("segments_v") =>
            {
                let u = if node.contains_key("segments_u") {
                    None
                } else {
                    Some(count(number("radius")?, 1.0)?)
                };
                let v = if node.contains_key("segments_v") {
                    None
                } else if op == Some("sphere") {
                    let u = match u {
                        Some(count) => count,
                        None => number("segments_u")? as u32,
                    };
                    Some(aligned_count(f64::from(u / 2), 8, 2, max, span)?)
                } else {
                    // A capsule's latitude subdivision covers one hemisphere.
                    Some(count(number("radius")?, 0.25)?)
                };
                (u.map(|u| ("segments_u", u)), v.map(|v| ("segments_v", v)))
            }
            Some("torus")
                if !node.contains_key("major_segments") || !node.contains_key("minor_segments") =>
            {
                let minor = number("minor_radius")?;
                let major = if node.contains_key("major_segments") {
                    None
                } else {
                    // The outermost parallel has the largest chord error.
                    Some((
                        "major_segments",
                        count(number("major_radius")? + minor, 1.0)?,
                    ))
                };
                let minor = if node.contains_key("minor_segments") {
                    None
                } else {
                    Some(("minor_segments", count(minor, 1.0)?))
                };
                (major, minor)
            }
            _ => return Ok(()),
        };
        for (key, segments) in first.into_iter().chain(second) {
            self.json_bytes.field(key, true)?;
            let value = Json::from(segments);
            self.json_bytes.value(&value)?;
            let child = self.map.key(id, key, self.ledger)?;
            self.origin(child, span, None)?;
            self.insert_fixed(node, key, value)?;
        }
        Ok(())
    }

    fn revolve_radius(&self, node: &Map<String, Json>, span: TextSpan) -> Result<f64, TextError> {
        let Some(points) = node.get("points_rz").and_then(Json::as_array) else {
            return Err(TextError::invalid(
                span,
                "revolve needs `points_rz` to infer segments",
            ));
        };
        let mut radius: f64 = 0.0;
        for point in points {
            self.control.check()?;
            radius = radius.max(self.segment_number(point.get(0), span)?);
        }
        Ok(radius)
    }

    fn segment_number(&self, value: Option<&Json>, span: TextSpan) -> Result<f64, TextError> {
        if let Some(number) = value.and_then(Json::as_f64) {
            return Ok(number);
        }
        if let Some(parameter) = value
            .and_then(|value| value.get("$param"))
            .and_then(Json::as_str)
            .and_then(|name| self.selected.get(name))
        {
            let number = match *parameter {
                ParamValue::Float(number) => Ok(number),
                ParamValue::Int(number) => math::exact_i64_to_f64(number),
                ParamValue::Uint(number) => math::exact_u64_to_f64(number),
                _ => {
                    return Err(TextError::invalid(
                        span,
                        "segment inference requires a numeric parameter",
                    ));
                }
            };
            return number.map_err(|error| super::super::eval::typed_error(span, error.into()));
        }
        Err(TextError::coded(
            "bzi.segment_inference",
            span,
            "segment inference requires a numeric radius or subdivision count; use a natural expression or specify segments explicitly",
        ))
    }
}

fn chord_segments(
    radius: f64,
    tol: f64,
    turn: f64,
    max: u32,
    span: TextSpan,
) -> Result<u32, TextError> {
    const LADDER: [u32; 10] = [12, 16, 24, 32, 48, 64, 96, 128, 192, 256];
    let cosine = if tol >= radius {
        0.0
    } else {
        1.0 - tol / radius
    };
    let half_angle = math::acos_deg(cosine)
        .map_err(|error| super::super::eval::typed_error(span, error.into()))?;
    let raw = (turn * 180.0 / half_angle).ceil();
    if turn == 1.0 {
        if let Some(step) = LADDER
            .into_iter()
            .find(|&step| f64::from(step) >= raw && step <= max)
        {
            return Ok(step);
        }
        if raw > 256.0 && raw <= f64::from(max - max % 64) {
            return aligned_count(raw, 256, 64, max, span);
        }
    }
    aligned_count(raw, 16, 4, max, span)
}

fn aligned_count(
    raw: f64,
    min: u32,
    multiple: u32,
    max: u32,
    span: TextSpan,
) -> Result<u32, TextError> {
    let upper = max - max % multiple;
    check_limit(min as usize, upper as usize, "automatic segments")
        .map_err(|error| TextError::at(error, span))?;
    let count = raw.clamp(f64::from(min), f64::from(upper)) as u32;
    Ok(count.div_ceil(multiple) * multiple)
}
