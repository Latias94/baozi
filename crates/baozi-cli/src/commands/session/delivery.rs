use std::path::{Component, Path, PathBuf};

use baozi::session::{
    BuildAction, BuildRequest, CheckoutRecipeSpec, ContactConfig, DeliverySpec, DeliveryTarget,
    ExportSpec, MaterializationReport, MaterializeSpec, NormalHandedness, PoseRequest, QueryKind,
    RenderMode, RenderSpec, RenderView, RevisionTarget, SessionError, SessionRequest,
    exclude_session_path,
};

use crate::cli::session::{
    CheckoutArgs, DeliveryArgs, MaterializeArgs, OutputsArgs, SessionBuildArgs,
};
use crate::cli::{
    EngineTarget, NormalHandedness as NormalArg, RenderLayout, RenderMode as ModeArg,
    RenderView as ViewArg, UsdPhysicsDialectArg, is_usd_output,
};
use crate::commands::{Outcome, render};

use super::{CliSession, Invocation, OpenMode, Reply, edit, history, invalid};

type Result<T> = std::result::Result<T, SessionError>;

pub(super) fn target(target: Option<EngineTarget>) -> DeliverySpec {
    let mut spec = DeliverySpec::default();
    spec.target = match target {
        None => DeliveryTarget::None,
        Some(EngineTarget::Unity) => DeliveryTarget::Unity,
        Some(EngineTarget::Unreal) => DeliveryTarget::Unreal,
        Some(EngineTarget::Godot) => DeliveryTarget::Godot,
        Some(EngineTarget::Bevy) => DeliveryTarget::Bevy,
        Some(EngineTarget::Web) => DeliveryTarget::Web,
    };
    spec
}

pub(super) fn build(
    invocation: &mut Invocation<'_>,
    args: SessionBuildArgs,
) -> std::result::Result<Outcome, Box<dyn std::error::Error>> {
    invocation.with_store(args.path, OpenMode::Existing, args.outputs.dry_run, |cli| {
        let DeliveryArgs {
            target: engine,
            normal_handedness,
            uv,
            spatial,
            usd_physics_dialect,
            bake_at,
            embed_mating_metadata,
        } = args.delivery;
        let mut delivery = target(engine);
        delivery.normal_handedness = match normal_handedness {
            NormalArg::Auto => NormalHandedness::Auto,
            NormalArg::Opengl => NormalHandedness::Opengl,
            NormalArg::Directx => NormalHandedness::Directx,
        };
        delivery.embed_mating_metadata = embed_mating_metadata;
        delivery.max_batch_extent = spatial.max_batch_extent;
        delivery.lightmap_uv = spatial.lightmap_uv;
        uv.apply_session(&mut delivery);
        let bake = bake_at
            .map(|seconds| edit::at_time(seconds, args.verify.pose.clip.as_deref()))
            .transpose()?;
        let verify = edit::verification(&args.verify)?;
        let pose = verify.pose.clone();
        let lint = (args.lint
            || args.verify.strict
            || args.verify.no_strict
            || args.verify.fail_on.is_some()
            || verify.kinematic_sweep.is_some()
            || verify.contact_config != ContactConfig::default())
        .then_some(verify);
        let mut plan = output_plan(cli, args.outputs, bake)?;
        if usd_physics_dialect != UsdPhysicsDialectArg::Core {
            let mut selected = false;
            for export in &mut plan.exports {
                if export.format_hint().is_some_and(is_usd_output) {
                    export.usd_physics_dialect = usd_physics_dialect.into();
                    selected = true;
                }
            }
            if !selected {
                return Err(invalid("--usd-physics-dialect requires OpenUSD output"));
            }
        }
        let mut request = BuildRequest::default();
        request.revision = history::revision(cli, args.at.as_deref())?;
        request.lint = lint;
        request.pose = pose;
        request.delivery = delivery;
        request.renders = plan.renders;
        request.exports = plan.exports;
        request.materialize = plan.materialize;
        Reply::receipt(cli.execute(SessionRequest::Build(request))?)
    })
}

pub(super) fn checkout(
    invocation: &mut Invocation<'_>,
    args: CheckoutArgs,
) -> std::result::Result<Outcome, Box<dyn std::error::Error>> {
    invocation.with_store(args.path, OpenMode::Existing, args.dry_run, |cli| {
        let paths = std::iter::once(args.out)
            .chain(args.lock_out)
            .collect::<Vec<_>>();
        let (names, spec) = locations(cli, &paths, args.overwrite)?;
        let mut names = names.into_iter();
        let mut request = BuildRequest::default();
        request.revision = history::revision(cli, args.at.as_deref())?;
        request.checkout_recipe = Some(CheckoutRecipeSpec {
            filename: names.next().expect("checkout requests a filename"),
            template: args.template,
            asset_lock_filename: names.next(),
            format: args.format.into(),
        });
        request.materialize = Some(spec);
        Reply::receipt(cli.execute(SessionRequest::Build(request))?)
    })
}

pub(super) fn retained(
    invocation: &mut Invocation<'_>,
    args: MaterializeArgs,
) -> std::result::Result<Outcome, Box<dyn std::error::Error>> {
    invocation.existing(args.path, |cli| {
        let revision = history::revision(cli, args.at.as_deref())?;
        let (artifact_ids, spec) = if let Some(dir) = args.all_to {
            let output_dir = std::path::absolute(dir)?;
            cli.control.export_root = Some(existing_root(&output_dir)?);
            (
                Vec::new(),
                MaterializeSpec {
                    output_dir,
                    overwrite: args.overwrite,
                    target_filenames: Default::default(),
                },
            )
        } else {
            let id = args.artifact.expect("artifact selection required");
            let out = args.out.expect("artifact output required");
            let (mut names, mut spec) = locations(cli, &[out], args.overwrite)?;
            let name = names.pop().expect("single artifact output");
            let head = cli.session.head(&cli.control)?;
            // The read result carries the logical filename. Build streams the retained bytes.
            let metadata = cli.execute(SessionRequest::Query(QueryKind::ReadArtifact {
                store_instance_id: head.store_instance_id,
                artifact_id: id.clone(),
                offset: 0,
                max_bytes: 1,
            }))?;
            let original = &metadata.artifacts[0].filename;
            if *original != name {
                spec.target_filenames.insert(original.clone(), name);
            }
            (vec![id], spec)
        };
        let mut request = BuildRequest::default();
        request.action = BuildAction::Materialize;
        request.revision = revision;
        request.artifact_ids = artifact_ids;
        request.materialize = Some(spec);
        Reply::receipt(cli.execute(SessionRequest::Build(request))?)
    })
}

pub(super) struct OutputPlan {
    pub(super) renders: Vec<RenderSpec>,
    pub(super) exports: Vec<ExportSpec>,
    pub(super) materialize: Option<MaterializeSpec>,
}

pub(super) fn output_plan(
    cli: &mut CliSession,
    args: OutputsArgs,
    bake_at: Option<PoseRequest>,
) -> Result<OutputPlan> {
    let modes = if args.render.is_some() && args.modes.is_empty() {
        vec![ModeArg::Clay]
    } else {
        render::unique_modes(&args.modes)
    };
    let named_view = args
        .view
        .or_else(|| matches!(args.layout, Some(RenderLayout::Single)).then_some(ViewArg::Iso))
        .map(|view| match view {
            ViewArg::Iso => RenderView::Iso,
            ViewArg::Front => RenderView::Front,
            ViewArg::Back => RenderView::Back,
            ViewArg::Left => RenderView::Left,
            ViewArg::Right => RenderView::Right,
            ViewArg::Top => RenderView::Top,
            ViewArg::Bottom => RenderView::Bottom,
        });
    let view = args
        .inspection
        .orbit
        .map_or(named_view, |[azimuth_deg, elevation_deg]| {
            Some(RenderView::Orbit {
                azimuth_deg,
                elevation_deg,
            })
        });
    let mut paths = args.out;
    let export_count = paths.len();
    if let Some(render) = args.render {
        for &mode in &modes {
            paths.push(
                render::output_path(&render, mode.as_str(), modes.len() > 1).map_err(invalid)?,
            );
        }
    }
    if paths.is_empty() {
        return Ok(OutputPlan {
            renders: Vec::new(),
            exports: Vec::new(),
            materialize: None,
        });
    }
    let (names, spec) = locations(cli, &paths, args.overwrite)?;
    let mut names = names.into_iter();
    let exports = names
        .by_ref()
        .take(export_count)
        .map(|filename| {
            let mut spec = ExportSpec::new(filename);
            spec.bake_at = bake_at.clone();
            spec
        })
        .collect();
    let renders = names
        .zip(modes)
        .map(|(filename, mode)| RenderSpec {
            filename,
            mode: match mode {
                ModeArg::Clay => RenderMode::Clay,
                ModeArg::Normals => RenderMode::Normals,
                ModeArg::Wireframe => RenderMode::Wireframe,
                ModeArg::Meshlets => RenderMode::Meshlets,
                ModeArg::Albedo => RenderMode::Albedo,
                ModeArg::Shaded => RenderMode::Shaded,
                ModeArg::Contact => RenderMode::Contact,
                ModeArg::PartId => RenderMode::PartId,
                ModeArg::Depth => RenderMode::Depth,
            },
            view,
            size: args.size,
            show_grid: None,
            show_overlay: None,
            ssao: args.ssao.then_some(true),
            show_dimensions: args.show_dimensions.then_some(true),
            vlm_hud: None,
            studio_ibl: args.inspection.studio_ibl.then_some(true),
            focus_part: args.inspection.focus_part.clone(),
            ghost_alpha: args.inspection.ghost_alpha,
            clip_plane: args.inspection.clip_plane,
        })
        .collect();
    Ok(OutputPlan {
        renders,
        exports,
        materialize: Some(spec),
    })
}

pub(super) fn publish_heatmap(
    cli: &mut CliSession,
    path: PathBuf,
    bytes: Vec<u8>,
    overwrite: bool,
    revisions: &[RevisionTarget],
) -> Result<MaterializationReport> {
    let (names, spec) = locations(cli, &[path], overwrite)?;
    cli.session.materialize_generated(
        revisions,
        &spec,
        &[(names[0].clone(), bytes.into())],
        &cli.control,
    )
}

fn locations(
    cli: &mut CliSession,
    paths: &[PathBuf],
    overwrite: bool,
) -> Result<(Vec<String>, MaterializeSpec)> {
    let absolute = paths
        .iter()
        .map(|path| {
            let name = path
                .file_name()
                .ok_or_else(|| invalid("expected an output filename"))?;
            if path
                .as_os_str()
                .as_encoded_bytes()
                .rsplit(|&b| std::path::is_separator(char::from(b)))
                .next()
                != Some(name.as_encoded_bytes())
            {
                return Err(invalid(
                    "expected an output filename without a trailing separator",
                ));
            }
            std::path::absolute(path).map_err(Into::into)
        })
        .collect::<Result<Vec<_>>>()?;
    if cli.dry_run {
        // A dry run can use an in-memory store with no native session root.
        for path in &absolute {
            exclude_session_path(&cli.root, path)?;
        }
    }
    let first_parent = absolute[0].parent().expect("absolute output has a parent");
    let output_dir = first_parent
        .ancestors()
        .find(|candidate| {
            absolute.iter().all(|path| {
                path.parent()
                    .is_some_and(|parent| parent.starts_with(candidate))
            })
        })
        .ok_or_else(|| invalid("outputs must share a filesystem root"))?;
    let names = absolute.iter().map(|path| {
        path.strip_prefix(output_dir).expect("shared parent").components().map(|component| match component {
            Component::Normal(name) => name.to_str().ok_or_else(|| invalid("output filenames must be UTF-8")),
            _ => Err(invalid("output paths must be relative to their shared parent without '..' components")),
        }).collect::<Result<Vec<_>>>().map(|parts| parts.join("/"))
    }).collect::<Result<Vec<_>>>()?;
    // Artifact names stay relative to the shared parent even before it exists. Grant its
    // existing ancestor so preflight can check nested destinations without creating them.
    cli.control.export_root = Some(existing_root(output_dir)?);
    Ok((
        names,
        MaterializeSpec {
            output_dir: output_dir.to_owned(),
            overwrite,
            target_filenames: Default::default(),
        },
    ))
}

fn existing_root(path: &Path) -> Result<PathBuf> {
    path.ancestors()
        .find(|ancestor| ancestor.is_dir())
        .map(Path::to_owned)
        .ok_or_else(|| invalid("no existing directory contains the output"))
}
