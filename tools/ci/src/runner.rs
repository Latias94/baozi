//! Locate the checkout, manage scratch files, and run or display child processes.

use std::{
    env,
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::args::{Check, Options};

pub fn workspace_root(dry_run: bool) -> io::Result<PathBuf> {
    let cwd = env::current_dir()?;
    let find = |start: &Path| {
        start
            .ancestors()
            .find(|path| {
                path.join("Cargo.toml").is_file() && path.join("tools/ci/Cargo.toml").is_file()
            })
            .map(Path::to_path_buf)
    };
    let git_root = || {
        if dry_run {
            return None;
        }
        let output = Command::new("git")
            .args(["rev-parse", "--show-toplevel"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        find(Path::new(str::from_utf8(&output.stdout).ok()?.trim_end()))
    };
    env::var_os("CARGO_MANIFEST_DIR")
        .and_then(|path| find(&cwd.join(path)))
        .or_else(|| find(&cwd))
        .or_else(git_root)
        .or_else(|| find(Path::new(env!("CARGO_MANIFEST_DIR"))))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "could not find the Baozi workspace",
            )
        })
}

pub fn configured_path(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub struct Scratch {
    path: PathBuf,
    created: bool,
}

impl Scratch {
    pub fn new(dry_run: bool) -> io::Result<Self> {
        let parent = configured_path("RUNNER_TEMP").unwrap_or_else(|| {
            configured_path("AGENT_SCRATCH")
                .unwrap_or_else(|| env::temp_dir().join("agent-scratch"))
                .join("ephemeral/baozi")
        });
        if dry_run {
            return Ok(Self {
                path: parent.join("baozi-ci-dry-run"),
                created: false,
            });
        }

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let parent = env::current_dir()?.join(parent);
        fs::create_dir_all(&parent)?;
        let path = parent.join(format!("baozi-ci-{}-{stamp}", std::process::id()));
        fs::create_dir(&path)?;
        Ok(Self {
            path,
            created: true,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn directory(&self, name: &str) -> io::Result<PathBuf> {
        let directory = self.path.join(name);
        if self.created {
            fs::create_dir(&directory)?;
        }
        Ok(directory)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if self.created
            && let Err(error) = fs::remove_dir_all(&self.path)
        {
            eprintln!("ci: could not remove {}: {error}", self.path.display());
        }
    }
}

pub struct Step {
    pub check: Check,
    pub command: Command,
}

pub fn execute(root: &Path, steps: &mut [Step], options: &Options) -> bool {
    let mut failures = Vec::new();
    for step in steps.iter_mut() {
        let line = describe(root, &step.command);
        println!("[{}] {line}", step.check.name());
        if options.dry_run {
            continue;
        }
        let error = match step.command.status() {
            Ok(status) if status.success() => continue,
            Ok(status) => status.to_string(),
            Err(error) => error.to_string(),
        };
        eprintln!("ci: [{check}] {error}", check = step.check.name());
        failures.push((line, error));
        if !options.keep_going {
            return false;
        }
    }
    if options.dry_run {
        println!("Dry run: {} command(s), none executed.", steps.len());
    } else if !failures.is_empty() {
        eprintln!(
            "CI failed ({} of {} commands):",
            failures.len(),
            steps.len()
        );
        for (line, error) in &failures {
            eprintln!("  {line}: {error}");
        }
    }
    failures.is_empty()
}

fn describe(root: &Path, command: &Command) -> String {
    let mut parts = Vec::new();
    if let Some(path) = command.get_current_dir().filter(|path| *path != root) {
        parts.push(format!(
            "(in {})",
            quote(path.strip_prefix(root).unwrap_or(path).as_os_str())
        ));
    }
    parts.extend(
        command.get_envs().filter_map(|(key, value)| {
            Some(format!("{}={}", key.to_string_lossy(), quote(value?)))
        }),
    );
    parts.push(quote(command.get_program()));
    parts.extend(command.get_args().map(quote));
    parts.join(" ")
}

fn quote(value: &OsStr) -> String {
    let value = value.to_string_lossy();
    if !value.is_empty()
        && value
            .chars()
            .all(|character| character.is_alphanumeric() || "-_./\\:=+,@".contains(character))
    {
        value.into_owned()
    } else {
        format!("{value:?}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scratch_is_not_created_in_dry_run_and_cleans_up_after_execution() {
        let dry_run = Scratch::new(true).unwrap();
        assert!(!dry_run.created);
        assert!(!dry_run.directory("unused").unwrap().exists());

        let path = {
            let scratch = Scratch::new(false).unwrap();
            let directory = scratch.directory("payload").unwrap();
            fs::write(directory.join("output"), "test").unwrap();
            scratch.path().to_owned()
        };
        assert!(!path.exists());
    }

    #[test]
    fn command_display_preserves_argument_and_environment_boundaries() {
        let root = Path::new("workspace");
        let mut command = Command::new("python with spaces");
        command
            .current_dir(root.join("sidecar"))
            .env("RUSTDOCFLAGS", "-D warnings")
            .args(["--flag", "value with spaces"]);
        assert_eq!(
            describe(root, &command),
            "(in sidecar) RUSTDOCFLAGS=\"-D warnings\" \"python with spaces\" --flag \"value with spaces\""
        );
    }
}
