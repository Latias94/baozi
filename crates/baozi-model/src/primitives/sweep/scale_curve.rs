//! Insert scale knots into the sampled path before sweeping its profile.

use crate::ModelError;
use crate::budget::{ModelLedger, overflow, product};
use crate::csg::CsgControl;
use crate::path::{Path3D, segment, station_buffer};

use super::invalid_primitive;

pub(super) struct ScaleStations {
    pub(super) sampled: Vec<f64>,
    pub(super) inserted: Vec<ScaleKnot>,
}

pub(super) struct ScaleKnot {
    pub(super) span: usize,
    pub(super) fraction: f64,
    pub(super) scale: f64,
}

pub(super) fn insert_knots(
    path: &Path3D,
    curve: &[[f64; 2]],
    uniform_stations: bool,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<ScaleStations, ModelError> {
    validate_curve(curve, path.closed, ledger, control)?;
    let (stations, coincidence) = normalized_stations(path, uniform_stations, ledger, control)?;
    let curve = snap_knots(&stations, curve, coincidence, ledger, control)?;
    let scan = stations
        .len()
        .checked_add(curve.len())
        .ok_or_else(overflow)?;
    ledger.charge_work(product(scan, 2)?)?;
    let inserted = count_insertions(&stations, &curve, control)?;
    let rings = path
        .points
        .len()
        .checked_add(inserted)
        .ok_or_else(overflow)?;
    let segments = rings - usize::from(!path.closed);
    ledger.check_segments(u32::try_from(segments).map_err(|_| overflow())?)?;
    ledger.charge_buffer(path.points.len(), size_of::<f64>())?;
    ledger.charge_buffer(inserted, size_of::<ScaleKnot>())?;

    control.check()?;
    let mut sampled = station_buffer(path.points.len())?;
    let mut inserted = station_buffer(inserted)?;
    let mut right = 0;
    for (i, span) in stations.windows(2).enumerate() {
        control.check()?;
        let (start, end) = (span[0], span[1]);
        while curve.get(right).is_some_and(|&[t, _]| t <= start) {
            control.check()?;
            right += 1;
        }
        sampled.push(scale_at(&curve, right, start));
        while let Some(&[t, scale]) = curve.get(right)
            && t < end
        {
            control.check()?;
            inserted.push(ScaleKnot {
                span: i,
                fraction: (t - start) / (end - start),
                scale,
            });
            right += 1;
        }
    }
    // At t=1 a closed path returns to its first ring. Include the end ring only on an open path.
    if !path.closed {
        sampled.push(curve[curve.len() - 1][1]);
    }
    debug_assert_eq!(sampled.len() + inserted.len(), rings);
    Ok(ScaleStations { sampled, inserted })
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
    ledger.charge_work(segments.checked_add(count).ok_or_else(overflow)?)?;
    ledger.charge_buffer(count, size_of::<f64>())?;
    control.check()?;
    let mut stations = station_buffer(count)?;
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
    for (i, t) in stations.iter_mut().enumerate() {
        control.check()?;
        *t = if uniform {
            i as f64 / segments as f64
        } else {
            *t / total
        };
    }
    // Snap at a part per million of path length, allowing for rounding and a
    // metric floor on small parts. Bound the floor to a fraction of each span.
    Ok((stations, 1e-6_f64.max(1e-8 / total)))
}

fn snap_knots(
    stations: &[f64],
    curve: &[[f64; 2]],
    tolerance: f64,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Vec<[f64; 2]>, ModelError> {
    ledger.charge_buffer(curve.len(), size_of::<[f64; 2]>())?;
    ledger.charge_work(
        curve
            .len()
            .checked_add(stations.len())
            .ok_or_else(overflow)?,
    )?;
    let mut output: Vec<[f64; 2]> = station_buffer(curve.len())?;
    let mut span = 0;
    let mut previous_snapped = false;
    for &[t, scale] in curve {
        control.check()?;
        while span + 2 < stations.len() && t > stations[span + 1] {
            control.check()?;
            span += 1;
        }
        let [left, right] = [stations[span], stations[span + 1]];
        let nearest = if t - left <= right - t { left } else { right };
        let limit = tolerance.min(0.25 * (right - left));
        let snapped = (t - nearest).abs() <= limit;
        let t = if snapped { nearest } else { t };
        if let Some(last) = output.last_mut()
            && (t == last[0] || (!snapped && !previous_snapped && t - last[0] <= limit))
        {
            last[1] = scale;
        } else {
            output.push([t, scale]);
        }
        previous_snapped = snapped;
    }
    Ok(output)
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
