use baozi::eval::preview::SectionPlaneWarning;

use super::*;

pub(super) fn plan(
    args: &BuildArgs,
    scene: &Scene,
    pose: Option<&ScenePose>,
    contacts: &ContactAuditConfig,
    analysis: Option<&ContactAnalysis>,
    cancellation: &CancellationToken,
    report: &mut BuildReport,
) -> Result<(Vec<PlannedFile>, Option<SectionPlaneWarning>), Box<dyn Error>> {
    let mut planned = Vec::new();
    let Some(prefix) = &args.render else {
        return Ok((planned, None));
    };
    let config = render::preview_config(args.layout, args.view, args.inspection.orbit, args.size)?
        .with_budget(render::preview_budget(
            args.max_triangles,
            args.max_vertices,
            args.max_instances,
            args.max_memory_mb,
        ))
        .with_show_grid(!args.no_grid)
        .with_show_overlay(!args.no_overlay)
        .with_ssao(args.ssao)
        .with_show_dimensions(args.show_dimensions)
        .with_show_vlm_hud(args.vlm_hud)
        .with_highlight_backfaces(!args.no_backface_highlight)
        .with_shading_style(args.shading.unwrap_or_default().into())
        .with_studio_ibl(args.inspection.studio_ibl);
    let mut inspection = args.inspection.preview_inspection();
    inspection.section_plane = args.section_plane;
    let default_mode = [if args.shading.is_some() {
        RenderModeArg::Shaded
    } else {
        RenderModeArg::Clay
    }];
    let modes = render::unique_modes(args.modes.as_deref().unwrap_or(&default_mode));
    let multiple = modes.len() > 1;
    let mut warning = None;
    for mode in modes {
        let path = render::output_path(prefix, mode.as_str(), multiple)?;
        let config = config.with_mode(mode.into());
        let (bytes, preview) = render::encode_preview(
            scene,
            pose,
            &config,
            &inspection,
            Some(contacts),
            analysis,
            cancellation,
        )
        .map_err(|error| format!("render {}: {error}", path.display()))?;
        if warning.is_none() {
            warning = args.section_plane.and_then(|plane| {
                plane.outside_bounds(
                    &preview.coverage,
                    scene.space.unit_scale_to_meters.unwrap_or(1.0),
                )
            });
        }
        report.renders.push(render::output_json(
            mode.as_str(),
            &path,
            bytes.len(),
            &preview,
        ));
        planned.push((path, bytes));
    }
    Ok((planned, warning))
}
