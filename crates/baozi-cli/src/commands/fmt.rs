use std::error::Error;
use std::fs;
use std::io::Write;
use std::path::Path;

use baozi::CancellationToken;
use baozi::model::ModelBudget;
use baozi::model::recipe::text::{TextParseBudget, format_source_bzi_with_control};
use serde_json::json;

use crate::cli::FmtArgs;
use crate::output::OutputContext;

use super::{Outcome, recipe_input, render::checked_output_path};

pub(super) fn run(
    args: FmtArgs,
    cancellation: &CancellationToken,
    output: &mut OutputContext,
) -> Result<Outcome, Box<dyn Error>> {
    let budget = ModelBudget::default();
    let limits = TextParseBudget::for_model(&budget);
    let mut files = Vec::new();
    let mut passed = true;
    for file in &args.files {
        let result = (|| {
            let stdin = recipe_input::is_stdin(file);
            if !stdin && !recipe_input::has_extension(file, "bzi") {
                return Err("fmt requires a .bzi file".into());
            }
            let in_place = !args.check && !args.stdout;
            let path = in_place
                .then(|| checked_output_path(file, "fmt"))
                .transpose()?;
            let source = if stdin {
                recipe_input::read_stdin(limits.max_source_bytes, cancellation)?
            } else {
                let limit = limits.max_source_bytes;
                recipe_input::read(path.as_deref().unwrap_or(file), limit, limit, cancellation)?.1
            };
            let formatted = format_source_bzi_with_control(
                std::str::from_utf8(&source)?,
                &budget,
                &limits,
                recipe_input::control(cancellation),
            )?;
            let changed = formatted.as_bytes() != source;
            if args.stdout {
                output.stdout().write_all(formatted.as_bytes())?;
            } else if let Some(path) = path.filter(|_| changed) {
                replace(&path, &source, formatted.as_bytes(), cancellation)?;
            }
            Ok::<_, Box<dyn Error>>(changed)
        })();
        match result {
            Ok(changed) => {
                passed &= !args.check || !changed;
                if args.json {
                    files.push(json!({"path": file.display().to_string(), "changed": changed}));
                } else if !args.stdout && !output.quiet() {
                    let status = if !changed {
                        "unchanged"
                    } else if args.check {
                        "would format"
                    } else {
                        "formatted"
                    };
                    writeln!(output.stdout(), "{}: {status}", file.display())?;
                }
            }
            Err(error) => {
                passed = false;
                if args.json {
                    files.push(json!({
                        "path": file.display().to_string(),
                        "changed": null,
                        "error": error.to_string(),
                    }));
                } else {
                    output.error(format_args!("{}:{error}", file.display()));
                }
            }
        }
        if cancellation.is_cancelled() {
            break;
        }
    }
    if args.json {
        output.json(&json!({"passed": passed, "files": files}))?;
    }
    Ok(if passed {
        Outcome::Success
    } else {
        Outcome::Failed
    })
}

fn replace(
    path: &Path,
    source: &[u8],
    formatted: &[u8],
    cancellation: &CancellationToken,
) -> Result<(), Box<dyn Error>> {
    checked_output_path(path, "fmt")?;
    let permissions = fs::symlink_metadata(path)?.permissions();
    let mut temp = tempfile::Builder::new()
        .prefix(".baozi-fmt-")
        .tempfile_in(path.parent().ok_or("expected a parent directory")?)?;
    temp.write_all(formatted)?;
    temp.flush()?;
    temp.as_file().set_permissions(permissions)?;
    recipe_input::control(cancellation).check()?;
    checked_output_path(temp.path(), "fmt")?;
    checked_output_path(path, "fmt")?;
    let current = recipe_input::read(path, source.len(), source.len(), cancellation)?.1;
    if current != source {
        return Err("input changed while it was being formatted".into());
    }
    checked_output_path(path, "fmt")?;
    temp.persist(path)?;
    Ok(())
}
