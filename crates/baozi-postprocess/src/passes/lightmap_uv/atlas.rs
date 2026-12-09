use super::{Chart, GenerateLightmapUv, PostProcessError, PostProcessErrorKind, Work};

pub(super) fn pack(
    charts: &mut [Chart],
    pass: GenerateLightmapUv,
    work: &Work<'_, '_>,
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
    let mut fit = |scale: f64| -> Result<bool, PostProcessError> {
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
                return Ok(false);
            }
            chart.cell = [
                [(x + gutter) as u32, (y + gutter) as u32],
                [(x + w - gutter) as u32, (y + h - gutter) as u32],
            ];
            x += w;
            shelf_height = shelf_height.max(h);
        }
        Ok(true)
    };
    let mut high = (resolution - 2 * gutter) as f64;
    if !fit(high)? {
        let mut low = 0.0;
        if !fit(low)? {
            return Err(PostProcessErrorKind::LimitExceeded(
                "lightmap UV charts and gutters cannot fit in the atlas".into(),
            )
            .into());
        }
        for _ in 0..24 {
            let middle = f64::midpoint(low, high);
            if fit(middle)? {
                low = middle;
            } else {
                high = middle;
            }
        }
        fit(low)?;
    }
    work.sort(charts, |a, b| a.faces.start.cmp(&b.faces.start))
}
