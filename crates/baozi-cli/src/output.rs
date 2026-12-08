//! Route human reports, diagnostics, and machine-readable output to their streams.

use std::env;
use std::fmt::Display;
use std::io::{self, IsTerminal, Write};

use baozi::import::Severity;
use baozi::{AssetPath, Diagnostic};
use serde::Serialize;
use serde::ser::{SerializeSeq, Serializer as _};
use serde_json::{Value, json};

use crate::cli::ColorChoice;

pub(crate) struct OutputContext {
    stdout: Stdout,
    stderr: io::Stderr,
    color_stdout: bool,
    color_stderr: bool,
    quiet: bool,
}

impl OutputContext {
    pub(crate) fn new(choice: ColorChoice, json: bool, quiet: bool) -> Self {
        let stdout = io::stdout();
        let stderr = io::stderr();
        let color = !json
            && env::var_os("NO_COLOR").is_none()
            && match choice {
                ColorChoice::Never => false,
                ColorChoice::Always => true,
                ColorChoice::Auto => {
                    env::var_os("CLICOLOR_FORCE").is_some_and(|value| !value.is_empty())
                        || env::var_os("TERM").as_deref() != Some("dumb".as_ref())
                }
            };
        Self {
            color_stdout: color && stdout.is_terminal(),
            color_stderr: color && stderr.is_terminal(),
            stdout: Stdout {
                inner: stdout.lock(),
                broken_pipe: false,
            },
            stderr,
            quiet,
        }
    }

    pub(crate) fn stdout(&mut self) -> &mut impl Write {
        &mut self.stdout
    }

    pub(crate) fn flush(&mut self) -> io::Result<()> {
        self.stdout.flush()
    }

    pub(crate) fn stdout_broken_pipe(&self) -> bool {
        self.stdout.broken_pipe
    }

    pub(crate) const fn quiet(&self) -> bool {
        self.quiet
    }

    pub(crate) fn heading(&mut self, label: &str, rest: impl Display) -> io::Result<()> {
        if self.color_stdout {
            writeln!(self.stdout, "\x1b[1m{label}\x1b[0m{rest}")
        } else {
            writeln!(self.stdout, "{label}{rest}")
        }
    }

    pub(crate) fn error(&mut self, error: impl Display) {
        let prefix = if self.color_stderr {
            "\x1b[31merror\x1b[0m:"
        } else {
            "error:"
        };
        let _ = writeln!(self.stderr, "{prefix} {error}");
    }

    pub(crate) fn diagnostic(
        &mut self,
        stage: &str,
        severity: Severity,
        diagnostic: impl Display,
    ) -> io::Result<()> {
        if self.quiet && severity != Severity::Error {
            return Ok(());
        }
        if self.color_stderr {
            let diagnostic = diagnostic.to_string();
            let name = severity_name(severity);
            if let Some(rest) = diagnostic.strip_prefix(name) {
                let color = match severity {
                    Severity::Info => "36",
                    Severity::Warning => "33",
                    Severity::Error => "31",
                };
                return writeln!(self.stderr, "{stage}: \x1b[{color}m{name}\x1b[0m{rest}");
            }
            return writeln!(self.stderr, "{stage}: {diagnostic}");
        }
        writeln!(self.stderr, "{stage}: {diagnostic}")
    }

    pub(crate) fn json(&mut self, value: &impl Serialize) -> io::Result<()> {
        serde_json::to_writer_pretty(&mut self.stdout, value)?;
        writeln!(self.stdout)
    }

    pub(crate) fn json_array(
        &mut self,
        records: impl Iterator<Item = impl Serialize>,
    ) -> io::Result<()> {
        let mut writer = serde_json::Serializer::pretty(&mut self.stdout);
        let mut array = writer.serialize_seq(None)?;
        for record in records {
            array.serialize_element(&record)?;
        }
        array.end()?;
        writeln!(self.stdout)
    }

    pub(crate) fn progress(operation: &str, stage: &str, fraction: Option<f32>) {
        let mut writer = io::stderr().lock();
        if let Some(fraction) = fraction {
            let _ = writeln!(
                writer,
                "progress: {operation} {stage} {:.0}%",
                fraction * 100.0
            );
        } else {
            let _ = writeln!(writer, "progress: {operation} {stage}");
        }
    }

    pub(crate) fn batch_progress(&mut self, index: usize, total: usize, path: impl Display) {
        let _ = writeln!(self.stderr, "[{index}/{total}] {path}");
    }
}

struct Stdout {
    inner: io::StdoutLock<'static>,
    broken_pipe: bool,
}

impl Write for Stdout {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.inner.write(buffer).inspect_err(|error| {
            self.broken_pipe |= error.kind() == io::ErrorKind::BrokenPipe;
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush().inspect_err(|error| {
            self.broken_pipe |= error.kind() == io::ErrorKind::BrokenPipe;
        })
    }
}

pub(crate) fn diagnostics_json(diagnostics: &[Diagnostic]) -> Vec<Value> {
    diagnostics
        .iter()
        .map(|diagnostic| {
            let location = diagnostic.location.as_ref().map(|location| {
                json!({
                    "path": location.path.as_ref().map(AssetPath::as_str),
                    "line": location.line,
                    "column": location.column,
                    "byte_span": location.byte_span,
                })
            });
            diagnostic_json(
                diagnostic.severity,
                diagnostic.code,
                &diagnostic.message,
                location,
            )
        })
        .collect()
}

pub(crate) fn diagnostic_json(
    severity: Severity,
    code: &str,
    message: &str,
    location: Option<Value>,
) -> Value {
    json!({"severity": severity_name(severity), "code": code, "message": message, "location": location})
}

fn severity_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Info => "info",
        Severity::Warning => "warning",
        Severity::Error => "error",
    }
}
