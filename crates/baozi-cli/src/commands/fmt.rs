use std::error::Error;
use std::fs;
use std::io::{self, Write};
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
    let limits = TextParseBudget::extended_loop_budget(&budget);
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
            let limit = limits.max_source_bytes;
            let original = path.as_deref().map(fs::symlink_metadata).transpose()?;
            let source = if stdin {
                recipe_input::read_stdin(limit, cancellation)?
            } else {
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
            } else if let Some((path, original)) = path.zip(original).filter(|_| changed) {
                replace(
                    &path,
                    &original,
                    &source,
                    formatted.as_bytes(),
                    cancellation,
                )?;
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
    original: &fs::Metadata,
    source: &[u8],
    formatted: &[u8],
    cancellation: &CancellationToken,
) -> Result<(), Box<dyn Error>> {
    checked_output_path(path, "fmt")?;
    let permissions = original.permissions();
    if permissions.readonly() {
        return Err(
            io::Error::new(io::ErrorKind::PermissionDenied, "input file is read-only").into(),
        );
    }
    // Ask the OS for write access to the original, including any ACL restrictions.
    let input = fs::OpenOptions::new().read(true).write(true).open(path)?;
    ensure_same_input(original, &input.metadata()?)?;
    let mut temp = tempfile::Builder::new()
        .prefix(".baozi-fmt-")
        .tempfile_in(path.parent().ok_or("expected a parent directory")?)?;
    temp.write_all(formatted)?;
    temp.flush()?;
    #[cfg(unix)]
    preserve_owner(temp.as_file(), original)?;
    temp.as_file().set_permissions(permissions)?;
    recipe_input::control(cancellation).check()?;
    checked_output_path(temp.path(), "fmt")?;
    checked_output_path(path, "fmt")?;
    let current = recipe_input::read_bounded(&input, source.len(), cancellation)?;
    if current != source {
        return Err(input_changed().into());
    }
    // Close the read/write probe handle before atomic rename; Windows refuses to replace an open file.
    drop(input);
    publish(path, original, temp)
}

#[cfg(unix)]
fn preserve_owner(file: &fs::File, original: &fs::Metadata) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, fchown};

    let current = file.metadata()?;
    let owner = (original.uid() != current.uid()).then_some(original.uid());
    let group = (original.gid() != current.gid()).then_some(original.gid());
    if owner.is_some() || group.is_some() {
        fchown(file, owner, group)?;
    }
    Ok(())
}

fn publish(
    path: &Path,
    original: &fs::Metadata,
    temp: tempfile::NamedTempFile,
) -> Result<(), Box<dyn Error>> {
    checked_output_path(path, "fmt")?;
    // The handle just read may refer to an old inode after a concurrent rename.
    ensure_same_input(original, &fs::symlink_metadata(path)?)?;
    temp.persist(path)?;
    Ok(())
}

fn ensure_same_input(original: &fs::Metadata, current: &fs::Metadata) -> io::Result<()> {
    if !current.is_file()
        || original.len() != current.len()
        || original.modified()? != current.modified()?
        || original.permissions() != current.permissions()
    {
        return Err(input_changed());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (
            original.dev(),
            original.ino(),
            original.ctime(),
            original.ctime_nsec(),
        ) != (
            current.dev(),
            current.ino(),
            current.ctime(),
            current.ctime_nsec(),
        ) {
            return Err(input_changed());
        }
    }
    Ok(())
}

fn input_changed() -> io::Error {
    io::Error::other("input changed while it was being formatted")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_a_concurrent_save_after_reading_the_input() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("recipe.bzi");
        fs::write(&path, b"bzi 1").unwrap();
        let original = fs::metadata(&path).unwrap();
        fs::write(&path, b"bzi 1\n# an editor save").unwrap();
        let error = replace(
            &path,
            &original,
            b"bzi 1",
            b"bzi 1\n",
            &CancellationToken::new(),
        )
        .unwrap_err();
        assert_eq!(error.to_string(), input_changed().to_string());
        assert_eq!(fs::read(path).unwrap(), b"bzi 1\n# an editor save");
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_replaced_inode_even_with_the_same_bytes_and_mtime() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("recipe.bzi");
        fs::write(&path, b"bzi 1").unwrap();
        let original = fs::metadata(&path).unwrap();
        let mut replacement = tempfile::NamedTempFile::new_in(temp.path()).unwrap();
        replacement.write_all(b"bzi 1").unwrap();
        replacement
            .as_file()
            .set_permissions(original.permissions())
            .unwrap();
        replacement
            .as_file()
            .set_modified(original.modified().unwrap())
            .unwrap();
        let mut formatted = tempfile::NamedTempFile::new_in(temp.path()).unwrap();
        formatted.write_all(b"bzi 1\n").unwrap();
        // This editor saves after the formatter has already re-read the original bytes.
        replacement.persist(&path).unwrap();
        let error = publish(&path, &original, formatted).unwrap_err();
        assert_eq!(error.to_string(), input_changed().to_string());
        assert_eq!(fs::read(path).unwrap(), b"bzi 1");
    }
}
