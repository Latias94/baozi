//! Insert scale knots into the sampled path before sweeping its profile.

use crate::ModelError;
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::math::{Vec3D, add, mul_scalar, sub};
use crate::path::{MIN_SEGMENT_LENGTH, Path3D, segment, station_buffer};

use super::invalid_primitive;

pub(super) fn insert_knots(
    path: &Path3D,
    curve: &[[f64; 2]],
    uniform_stations: bool,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(Path3D, Vec<f64>), ModelError> {
    validate_curve(curve, path.closed, ledger, control)?;
    let (mut stations, coincidence) = normalized_stations(path, uniform_stations, ledger, control)?;
    // Snapping, counting and constructing the union each traverse the two sequences.
    let scan = stations
        .len()
        .checked_add(curve.len())
        .ok_or_else(overflow)?;
    ledger.charge_work(product(scan, 3)?)?;
    snap_stations(&mut stations, curve, coincidence, control)?;
    let inserted = count_insertions(&stations, curve, control)?;
    let rings = path
        .points
        .len()
        .checked_add(inserted)
        .ok_or_else(overflow)?;
    let segments = rings - usize::from(!path.closed);
    ledger.check_segments(u32::try_from(segments).map_err(|_| overflow())?)?;
    ledger.charge_buffer(rings, size_of::<Vec3D>() + size_of::<f64>())?;

    control.check()?;
    let mut points = station_buffer(rings)?;
    let mut scales = station_buffer(rings)?;
    let mut right = 0;
    for (i, span) in stations.windows(2).enumerate() {
        control.check()?;
        let (start, end) = (span[0], span[1]);
        while curve.get(right).is_some_and(|&[t, _]| t <= start) {
            control.check()?;
            right += 1;
        }
        let point = path.points[i];
        points.push(point);
        scales.push(scale_at(curve, right, start));
        let next = path.points[(i + 1) % path.points.len()];
        while let Some(&[t, scale]) = curve.get(right)
            && t < end
        {
            control.check()?;
            let fraction = (t - start) / (end - start);
            points.push(add(point, mul_scalar(sub(next, point), fraction)));
            scales.push(scale);
            right += 1;
        }
    }
    // At t=1 a closed path returns to its first ring. Include the end ring only on an open path.
    if !path.closed {
        points.push(path.points[path.points.len() - 1]);
        scales.push(curve[curve.len() - 1][1]);
    }
    debug_assert_eq!(points.len(), rings);
    Ok((
        Path3D {
            points,
            closed: path.closed,
            up_hint: path.up_hint,
            twist_deg: path.twist_deg,
        },
        scales,
    ))
}

fn validate_curve(
    curve: &[[f64; 2]],
    closed: bool,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    control.check()?;
    let Some(&[_, first_scale]) = curve.first() else {
        return Err(invalid_primitive(
            "profile_scale_curve needs at least one knot",
        ));
    };
    ledger.charge_work(curve.len())?;
    let mut previous_t = -1.0;
    let mut last_scale = first_scale;
    for &[t, scale] in curve {
        control.check()?;
        if !(0.0..=1.0).contains(&t) || t <= previous_t {
            return Err(invalid_primitive(
                "profile_scale_curve knots must increase strictly within [0, 1]",
            ));
        }
        if !scale.is_finite() || scale <= 0.0 {
            return Err(invalid_primitive(
                "profile_scale_curve scales must be finite and positive",
            ));
        }
        previous_t = t;
        last_scale = scale;
    }
    // The nearest knot supplies the scale beyond either end of the authored curve.
    if closed && (first_scale - last_scale).abs() > 1e-9 {
        return Err(invalid_primitive(
            "closed sweep profile_scale_curve must have matching endpoint scales",
        ));
    }
    Ok(())
}

fn normalized_stations(
    path: &Path3D,
    uniform: bool,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(Vec<f64>, f64), ModelError> {
    let rings = path.points.len();
    if rings < 2 + usize::from(path.closed) {
        return Err(invalid_primitive("insufficient sweep stations"));
    }
    let segments = rings - usize::from(!path.closed);
    ledger.check_segments(u32::try_from(segments).map_err(|_| overflow())?)?;
    let count = segments.checked_add(1).ok_or_else(overflow)?;
    ledger.charge_work(if uniform {
        count
    } else {
        segments.checked_add(count).ok_or_else(overflow)?
    })?;
    ledger.charge_buffer(count, size_of::<f64>())?;
    control.check()?;
    let mut stations = station_buffer(count)?;
    if uniform {
        for i in 0..=segments {
            control.check()?;
            stations.push(i as f64 / segments as f64);
        }
        return Ok((stations, 0.0));
    }
    let mut total = 0.0;
    let mut lost = 0.0;
    stations.push(total);
    for i in 0..segments {
        control.check()?;
        let corrected = segment(path.points[i], path.points[(i + 1) % rings])?.1 - lost;
        let next = total + corrected;
        lost = (next - total) - corrected;
        total = next;
        stations.push(total);
    }
    if !total.is_finite() {
        return Err(invalid_primitive("path length must be finite"));
    }
    for t in &mut stations {
        control.check()?;
        *t /= total;
    }
    // Positive chord lengths with compensated accumulation need only a few ulps
    // of tolerance. Keep a physical minimum for coincidences beyond rounding.
    Ok((
        stations,
        (8.0 * f64::EPSILON).max(MIN_SEGMENT_LENGTH / total),
    ))
}

fn snap_stations(
    stations: &mut [f64],
    curve: &[[f64; 2]],
    tolerance: f64,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    let mut knot = 0;
    for i in 1..stations.len() - 1 {
        control.check()?;
        let station = stations[i];
        while curve
            .get(knot)
            .is_some_and(|&[t, _]| t < station - tolerance || t <= stations[i - 1])
        {
            control.check()?;
            knot += 1;
        }
        if let Some(&[t, _]) = curve.get(knot)
            && (t - station).abs() <= tolerance
            && t < stations[i + 1]
        {
            stations[i] = t;
            knot += 1;
        }
    }
    Ok(())
}

fn count_insertions(
    stations: &[f64],
    curve: &[[f64; 2]],
    control: CsgControl<'_>,
) -> Result<usize, ModelError> {
    let mut station = 0;
    let mut inserted = 0usize;
    for &[t, _] in curve {
        control.check()?;
        while stations[station] < t {
            control.check()?;
            station += 1;
        }
        if stations[station] != t {
            inserted = inserted.checked_add(1).ok_or_else(overflow)?;
        }
    }
    Ok(inserted)
}

fn scale_at(curve: &[[f64; 2]], right: usize, t: f64) -> f64 {
    if right == 0 {
        return curve[0][1];
    }
    let [a, start] = curve[right - 1];
    let Some(&[b, end]) = curve.get(right) else {
        return start;
    };
    // Interpolate from the nearer endpoint to retain small positive values.
    let fraction = (t - a) / (b - a);
    if fraction <= 0.5 {
        start + (end - start) * fraction
    } else {
        end + (start - end) * ((b - t) / (b - a))
    }
}
