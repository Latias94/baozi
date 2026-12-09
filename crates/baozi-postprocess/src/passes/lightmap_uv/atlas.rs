use baozi_core::LogicalMesh;

use super::{
    Buffer, Chart, GenerateLightmapUv, PostProcessError, PostProcessErrorKind, ProjectedFace, Work,
    folded_face, orient,
};

// Both v and 1 - v are exact f32 values at these steps across [0, 1].
const V_STEP: f64 = 1.0 / (1_u32 << f32::MANTISSA_DIGITS) as f64;

pub(super) fn pack(
    charts: &mut Buffer<'_, Chart>,
    faces: &mut [ProjectedFace],
    mesh: &LogicalMesh,
    scale: f64,
    pass: GenerateLightmapUv,
    work: &Work<'_, '_>,
    locate: impl Fn(usize, PostProcessError) -> PostProcessError,
) -> Result<(), PostProcessError> {
    loop {
        pack_cells(&mut charts.values, pass, work, &locate)?;
        let count = charts.values.len();
        for index in 0..count {
            let chart = &mut charts.values[index];
            let primitive = chart.primitive;
            let at_primitive = |error| locate(primitive, error);
            let projected = &mut faces[chart.faces.clone()];
            let Some(folded) =
                quantize_chart(chart, projected, pass.resolution, work).map_err(at_primitive)?
            else {
                continue;
            };
            if projected.len() == 1 {
                return Err(at_primitive(PostProcessError::invalid(
                    "lightmap UV chart loses area at f32 precision",
                )));
            }
            // Nonincident edges can cross after rounding even when both faces
            // keep positive area. Cut the conflict and give it a new cell.
            projected.swap(folded, projected.len() - 1);
            let face = &projected[projected.len() - 1];
            let end = chart.faces.end;
            chart.faces.end -= 1;
            let isolated = Chart::new(end - 1..end, primitive, face.index, face.bounds);
            charts.push(isolated).map_err(at_primitive)?;
        }
        if charts.values.len() == count {
            return Ok(());
        }
        // Every retry has more charts. A new placement can change the rounding
        // even on charts that already passed, so start again from the geometry.
        for chart in &mut charts.values {
            work.tick()?;
            chart
                .reproject(&mesh.primitives[chart.primitive], faces, scale, work)
                .map_err(|error| locate(chart.primitive, error))?;
        }
    }
}

fn pack_cells(
    charts: &mut [Chart],
    pass: GenerateLightmapUv,
    work: &Work<'_, '_>,
    locate: impl FnOnce(usize, PostProcessError) -> PostProcessError,
) -> Result<(), PostProcessError> {
    let mut largest = 0.0_f64;
    for chart in &*charts {
        work.tick()?;
        largest = chart.bounds.extent().into_iter().fold(largest, f64::max);
    }
    work.sort(charts, |a, b| {
        let [aw, ah] = a.bounds.extent();
        let [bw, bh] = b.bounds.extent();
        bh.total_cmp(&ah)
            .then(bw.total_cmp(&aw))
            .then(a.faces.start.cmp(&b.faces.start))
    })?;
    let resolution = u64::from(pass.resolution);
    let gutter = u64::from(pass.gutter_px);
    let mut fit = |scale: f64| -> Result<Option<usize>, PostProcessError> {
        let (mut x, mut y, mut shelf_height) = (0, 0, 0);
        for chart in &mut *charts {
            work.tick()?;
            let [w, h] = chart
                .bounds
                .extent()
                .map(|extent| ((extent / largest) * scale).ceil().max(1.0) as u64 + 2 * gutter);
            if x + w > resolution {
                y += shelf_height;
                (x, shelf_height) = (0, 0);
            }
            if y + h > resolution {
                return Ok(Some(chart.primitive));
            }
            chart.cell = [
                [(x + gutter) as u32, (y + gutter) as u32],
                [(x + w - gutter) as u32, (y + h - gutter) as u32],
            ];
            x += w;
            shelf_height = shelf_height.max(h);
        }
        Ok(None)
    };
    let mut high = (resolution - 2 * gutter) as f64;
    if fit(high)?.is_some() {
        let mut low = 0.0;
        if let Some(primitive) = fit(low)? {
            return Err(locate(
                primitive,
                PostProcessErrorKind::LimitExceeded(
                    "lightmap UV charts and gutters cannot fit in the atlas".into(),
                )
                .into(),
            ));
        }
        for _ in 0..24 {
            let middle = f64::midpoint(low, high);
            if fit(middle)?.is_none() {
                low = middle;
            } else {
                high = middle;
            }
        }
        fit(low)?;
    }
    work.sort(charts, |a, b| a.faces.start.cmp(&b.faces.start))
}

fn quantize_chart(
    chart: &Chart,
    faces: &mut [ProjectedFace],
    resolution: u32,
    work: &Work<'_, '_>,
) -> Result<Option<usize>, PostProcessError> {
    let isolated = faces.len() == 1;
    let [min, max] = chart
        .cell
        .map(|point| point.map(|value| f64::from(value) / f64::from(resolution)));
    // Round both edges strictly inward so even a zero-gutter chart stays inside its cell.
    let lower = [
        (min[0] as f32).next_up(),
        (((min[1] / V_STEP).floor() + 1.0) * V_STEP) as f32,
    ];
    let upper = [
        (max[0] as f32).next_down(),
        (((max[1] / V_STEP).ceil() - 1.0) * V_STEP) as f32,
    ];
    let [w, h] = chart.bounds.extent();
    let size = w.max(h);
    if w <= 0.0 || h <= 0.0 || (0..2).any(|axis| lower[axis] >= upper[axis]) {
        return Err(PostProcessError::invalid(
            "lightmap UV chart is unrepresentable at f32 precision",
        ));
    }
    let span =
        std::array::from_fn::<_, 2, _>(|axis| f64::from(upper[axis]) - f64::from(lower[axis]));
    let scale = (span[0] / (w / size)).min(span[1] / (h / size));
    for face in &mut *faces {
        work.tick()?;
        let normalized = face
            .points
            .map(|point| std::array::from_fn(|axis| (point[axis] - chart.bounds.min[axis]) / size));
        let mut uv = normalized.map(|point| {
            std::array::from_fn(|axis| {
                rounded_coordinate(axis, f64::from(lower[axis]) + point[axis] * scale)
                    .clamp(lower[axis], upper[axis])
            })
        });
        if isolated {
            let [a, b, c] = face.points;
            let [u, v, w] = uv.map(|point| point.map(f64::from));
            if orient(u, v, w) <= 0.0 && orient(a, b, c) > 0.0 {
                uv = stabilize_triangle(normalized, lower, upper, span);
            }
        }
        *face = ProjectedFace::new(face.index, uv.map(|point| point.map(f64::from)));
    }
    folded_face(faces, chart.bounds, work)
}

fn rounded_coordinate(axis: usize, value: f64) -> f32 {
    if axis == 1 {
        ((value / V_STEP).round() * V_STEP) as f32
    } else {
        value as f32
    }
}

fn stabilize_triangle(
    points: [[f64; 2]; 3],
    lower: [f32; 2],
    upper: [f32; 2],
    span: [f64; 2],
) -> [[f32; 2]; 3] {
    // Align the longest edge with the cell's wider axis. Its endpoints then
    // round to the same ordinate, and one step on the other axis protects winding.
    let edge = |i: usize| {
        let [a, b] = [points[i], points[(i + 1) % 3]];
        [b[0] - a[0], b[1] - a[1]]
    };
    let length_squared = |[x, y]: [f64; 2]| x * x + y * y;
    let side = (0..3)
        .max_by(|&a, &b| length_squared(edge(a)).total_cmp(&length_squared(edge(b))))
        .expect("triangle has three sides");
    let [a, b, c] = std::array::from_fn(|i| points[(side + i) % 3]);
    let [dx, dy] = edge(side);
    let base_squared = length_squared([dx, dy]);
    let along = (dx * (c[0] - a[0]) + dy * (c[1] - a[1])) / base_squared;
    let axis = usize::from(span[1] > span[0]);
    let height = (orient(a, b, c) / base_squared) * span[axis];
    let middle = rounded_coordinate(axis, f64::from(lower[axis]) + along * span[axis])
        .clamp(lower[axis], upper[axis]);
    let mut uv = if axis == 0 {
        let top = rounded_coordinate(1, f64::from(lower[1]) + height)
            .clamp(lower[1] + V_STEP as f32, upper[1]);
        [lower, [upper[0], lower[1]], [middle, top]]
    } else {
        let left = (f64::from(upper[0]) - height) as f32;
        let left = left.clamp(lower[0], upper[0].next_down());
        [[upper[0], lower[1]], upper, [left, middle]]
    };
    uv.rotate_right(side);
    uv
}
