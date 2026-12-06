use std::path::{Component, Path, PathBuf};

use baozi::import::util::uri::{DataUri, decode_data_uri};
use baozi::session::{
    BuildAction, BuildRequest, CheckoutRecipeSpec, DeliverySpec, DeliveryTarget, ExportSpec,
    MaterializationReport, MaterializeSpec, NormalHandedness, PoseRequest, QueryKind, RenderMode,
    RenderSpec, RenderView, SessionError, SessionErrorKind, SessionReceipt, SessionRequest,
    VerifySpec, materialize,
};
use baozi::{ImportMode, SharedBytes};

use crate::cli::session::{
    CheckoutArgs, DeliveryArgs, MaterializeArgs, OutputsArgs, SessionBuildArgs,
};
use crate::cli::{
    EngineTarget, NormalHandedness as NormalArg, RenderLayout, RenderMode as ModeArg,
    RenderView as ViewArg,
};
use crate::commands::{Outcome, render};

use super::{CliSession, Invocation, OpenMode, Reply, edit, history, invalid};

type Result<T> = std::result::Result<T, SessionError>;

pub(super) fn target(target: Option<EngineTarget>) -> DeliverySpec {
    DeliverySpec {
        target: match target {
            None => DeliveryTarget::None,
            Some(EngineTarget::Unity) => DeliveryTarget::Unity,
            Some(EngineTarget::Unreal) => DeliveryTarget::Unreal,
            Some(EngineTarget::Godot) => DeliveryTarget::Godot,
            Some(EngineTarget::Bevy) => DeliveryTarget::Bevy,
            Some(EngineTarget::Web) => DeliveryTarget::Web,
        },
        ..DeliverySpec::default()
    }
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
            bake_at,
            clip,
            embed_mating_metadata,
        } = args.delivery;
        let mut delivery = target(engine);
        delivery.normal_handedness = match normal_handedness {
            NormalArg::Auto => NormalHandedness::Auto,
            NormalArg::Opengl => NormalHandedness::Opengl,
            NormalArg::Directx => NormalHandedness::Directx,
        };
        delivery.embed_mating_metadata = embed_mating_metadata;
        uv.apply_session(&mut delivery);
        let bake = bake_at
            .map(|seconds| edit::at_time(seconds, clip.as_deref()))
            .transpose()?;
        let plan = output_plan(cli, args.outputs, bake)?;
        let request = BuildRequest {
            revision: history::revision(cli, args.at.as_deref())?,
            lint: (args.lint || args.strict).then(|| VerifySpec {
                strict: args.strict,
                ..VerifySpec::default()
            }),
            delivery,
            renders: plan.renders,
            exports: plan.exports,
            materialize: plan.materialize,
            ..BuildRequest::default()
        };
        Reply::receipt(cli.execute(SessionRequest::Build(request))?)
    })
}

pub(super) fn checkout(
    invocation: &mut Invocation<'_>,
    args: CheckoutArgs,
) -> std::result::Result<Outcome, Box<dyn std::error::Error>> {
    invocation.existing(args.path, |cli| {
        let paths = std::iter::once(args.out)
            .chain(args.lock_out)
            .collect::<Vec<_>>();
        let (names, spec) = locations(cli, &paths, args.overwrite)?;
        let mut names = names.into_iter();
        let request = BuildRequest {
            revision: history::revision(cli, args.at.as_deref())?,
            checkout_recipe: Some(CheckoutRecipeSpec {
                filename: names.next().expect("checkout requests a filename"),
                template: args.template,
                asset_lock_filename: names.next(),
            }),
            materialize: Some(spec),
            ..BuildRequest::default()
        };
        Reply::receipt(cli.execute(SessionRequest::Build(request))?)
    })
}

pub(super) fn retained(
    invocation: &mut Invocation<'_>,
    args: MaterializeArgs,
) -> std::result::Result<Outcome, Box<dyn std::error::Error>> {
    invocation.existing(args.path, |cli| {
        let revision = history::revision(cli, args.at.as_deref())?;
        if let Some(dir) = args.all_to {
            let output_dir = std::path::absolute(dir)?;
            cli.control.export_root = Some(existing_root(&output_dir)?);
            let request = BuildRequest {
                action: BuildAction::Materialize,
                revision,
                materialize: Some(MaterializeSpec {
                    output_dir,
                    overwrite: args.overwrite,
                    target_filenames: Default::default(),
                }),
                ..BuildRequest::default()
            };
            return Reply::receipt(cli.execute(SessionRequest::Build(request))?);
        }
        let id = args.artifact.expect("artifact selection required");
        let out = args.out.expect("artifact output required");
        let selected = cli.execute(SessionRequest::Query(QueryKind::Summary {
            revision: revision.clone(),
        }))?;
        let (names, spec) = locations(cli, &[out], args.overwrite)?;
        let first = read_chunk(cli, &selected.head.store_instance_id, &id, 0)?;
        if first.artifacts[0].filename == names[0] {
            let request = BuildRequest {
                action: BuildAction::Materialize,
                revision,
                artifact_ids: vec![id],
                materialize: Some(spec),
                ..BuildRequest::default()
            };
            return Reply::receipt(cli.execute(SessionRequest::Build(request))?);
        }
        let (mut receipt, bytes) = artifact_bytes(cli, first)?;
        let sequence = history::revision_sequence(cli, &revision, &selected.head)?;
        receipt.materialization = Some(materialize(
            Some(&cli.root),
            &spec,
            &[(names[0].clone(), bytes)],
            &[],
            sequence,
            &cli.control,
        )?);
        Reply::receipt(receipt)
    })
}

fn read_chunk(
    cli: &CliSession,
    store_instance_id: &str,
    artifact_id: &str,
    offset: u64,
) -> Result<SessionReceipt> {
    cli.execute(SessionRequest::Query(QueryKind::ReadArtifact {
        store_instance_id: store_instance_id.into(),
        artifact_id: artifact_id.into(),
        offset,
        max_bytes: 4 * 1024 * 1024,
    }))
}

fn artifact_bytes(
    cli: &CliSession,
    mut receipt: SessionReceipt,
) -> Result<(SessionReceipt, SharedBytes)> {
    let artifact = &receipt.artifacts[0];
    let limit = cli.session.budget().max_artifact_bytes;
    let capacity = usize::try_from(artifact.byte_len)
        .ok()
        .filter(|&size| size <= limit)
        .ok_or_else(|| {
            SessionError::new(
                SessionErrorKind::BudgetExceeded,
                "artifact exceeds delivery budget",
            )
        })?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(capacity)
        .map_err(|error| SessionError::new(SessionErrorKind::BudgetExceeded, error))?;
    let mut chunk = receipt
        .artifact_chunk
        .take()
        .expect("artifact read returns a chunk");
    loop {
        cli.control.check()?;
        let data = DataUri {
            metadata: "",
            is_base64: true,
            payload: &chunk.data_base64,
        };
        let decoded = decode_data_uri(&data, (capacity - bytes.len()) as u64, ImportMode::Strict)
            .map_err(invalid)?;
        bytes.extend(decoded);
        if chunk.eof {
            break;
        }
        chunk = read_chunk(
            cli,
            &artifact.store_instance_id,
            &artifact.artifact_id,
            bytes.len() as u64,
        )?
        .artifact_chunk
        .expect("artifact read returns a chunk");
    }
    Ok((receipt, bytes.into()))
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
    let view = args
        .view
        .or_else(|| matches!(args.layout, Some(RenderLayout::Single)).then_some(ViewArg::Iso));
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
        .map(|filename| ExportSpec {
            filename,
            format: None,
            bake_at: bake_at.clone(),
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
            },
            view: view.map(|view| match view {
                ViewArg::Iso => RenderView::Iso,
                ViewArg::Front => RenderView::Front,
                ViewArg::Back => RenderView::Back,
                ViewArg::Left => RenderView::Left,
                ViewArg::Right => RenderView::Right,
                ViewArg::Top => RenderView::Top,
                ViewArg::Bottom => RenderView::Bottom,
            }),
            size: args.size,
        })
        .collect();
    Ok(OutputPlan {
        renders,
        exports,
        materialize: (!args.dry_run).then_some(spec),
    })
}

pub(super) fn publish_heatmap(
    cli: &mut CliSession,
    path: PathBuf,
    bytes: Vec<u8>,
    overwrite: bool,
    sequence: u64,
) -> Result<MaterializationReport> {
    let (names, spec) = locations(cli, &[path], overwrite)?;
    materialize(
        Some(&cli.root),
        &spec,
        &[(names[0].clone(), bytes.into())],
        &[],
        sequence,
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
