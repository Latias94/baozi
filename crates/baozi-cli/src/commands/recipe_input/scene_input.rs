use super::*;

pub(in crate::commands) struct SceneInput {
    pub(in crate::commands) scene: Scene,
    pub(in crate::commands) format: FormatInfo,
    pub(in crate::commands) diagnostics: Vec<Value>,
    pub(in crate::commands) inputs: Vec<PathBuf>,
}

pub(in crate::commands) struct SceneInputOptions<'a> {
    pub(in crate::commands) quality: BuildQuality,
    pub(in crate::commands) import: &'a ImportArgs,
    pub(in crate::commands) scene: Option<usize>,
    pub(in crate::commands) human: bool,
    pub(in crate::commands) progress: bool,
}

pub(in crate::commands) fn load_scene(
    path: &Path,
    pairs: &[(String, String)],
    options: &SceneInputOptions<'_>,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<SceneInput, Box<dyn Error>> {
    let import = options.import;
    if !is_recipe(path) {
        let importer = crate::commands::importer(
            import.strict,
            import.gltf_strict_preset,
            (&import.limits).into(),
            options.scene,
            cancellation,
        );
        let importer = crate::commands::with_import_progress(importer, options.progress);
        let report = crate::commands::read(&importer, path, options.scene, options.human, output)?;
        let root = path.parent().unwrap_or_else(|| Path::new("."));
        let inputs = std::iter::once(path.to_owned())
            .chain(
                report
                    .observed_assets
                    .iter()
                    .map(|asset| root.join(asset.path.as_str())),
            )
            .collect();
        return Ok(SceneInput {
            scene: report.scene,
            format: report.format,
            diagnostics: diagnostics_json(&report.diagnostics),
            inputs,
        });
    }
    let canonical = path.canonicalize()?;
    let root = canonical.parent().ok_or("recipe has no parent directory")?;
    let strict = import
        .strict
        .then(|| import.gltf_strict_preset.unwrap_or_default());
    let mut resolver = Resolver::new(root.to_owned(), canonical.clone(), strict, cancellation)?
        .with_limits((&import.limits).into());
    let compile_options = FileCompileOptions {
        quality: options.quality,
        ..FileCompileOptions::default()
    };
    let (compiled, _) = compile_file(
        &canonical,
        pairs,
        &compile_options,
        &mut resolver,
        cancellation,
        &mut BTreeMap::new(),
    )?;
    let mut diagnostics = diagnostics_json(&resolver.diagnostics);
    if options.human {
        crate::commands::write_import_diagnostics(&resolver.diagnostics, output)?;
    }
    for diagnostic in compiled.diagnostics {
        let severity = match diagnostic.severity {
            baozi::model::DiagnosticSeverity::Info => Severity::Info,
            baozi::model::DiagnosticSeverity::Warning => Severity::Warning,
        };
        if options.human {
            output.diagnostic(
                "model",
                severity,
                format_args!("{}: {}", diagnostic.code, diagnostic.message),
            )?;
        }
        diagnostics.push(diagnostic_json(
            severity,
            &diagnostic.code,
            &diagnostic.message,
            None,
        ));
    }
    Ok(SceneInput {
        scene: compiled.scene,
        format: format(path),
        diagnostics,
        inputs: resolver.into_resolved_inputs(),
    })
}
