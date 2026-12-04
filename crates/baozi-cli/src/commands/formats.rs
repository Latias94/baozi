//! List the formats registered at runtime and the available conversion options.

use std::io::{self, Write};

use baozi::{Exporter, Importer};
use clap::ValueEnum;
use serde::Serialize;

use crate::cli::{EngineTarget, Preset, Space};
use crate::output::OutputContext;

#[derive(Serialize)]
struct Format {
    id: &'static str,
    name: &'static str,
    extensions: Vec<&'static str>,
}

impl Format {
    fn new(id: &'static str, name: &'static str, extensions: &[&'static str]) -> Self {
        let mut extensions = extensions.to_vec();
        extensions.sort_unstable();
        Self {
            id,
            name,
            extensions,
        }
    }
}

#[derive(Serialize)]
struct Capabilities {
    importers: Vec<Format>,
    exporters: Vec<Format>,
    presets: Vec<String>,
    spaces: Vec<String>,
    targets: Vec<String>,
}

pub(super) fn run(json: bool, output: &mut OutputContext) -> io::Result<()> {
    if !json && output.quiet() {
        return Ok(());
    }
    let mut importers: Vec<_> = Importer::default()
        .registry()
        .formats()
        .map(|format| Format::new(format.id, format.name, format.extensions))
        .collect();
    let mut exporters: Vec<_> = Exporter::default()
        .registry()
        .formats()
        .map(|format| Format::new(format.id, format.name, format.extensions))
        .collect();
    importers.sort_unstable_by_key(|format| format.id);
    exporters.sort_unstable_by_key(|format| format.id);
    let capabilities = Capabilities {
        importers,
        exporters,
        presets: values::<Preset>(),
        spaces: values::<Space>(),
        targets: values::<EngineTarget>(),
    };
    if json {
        output.json(&capabilities)
    } else {
        output.heading("Import formats", "")?;
        table(&capabilities.importers, output.stdout())?;
        writeln!(output.stdout())?;
        output.heading("Export formats", "")?;
        table(&capabilities.exporters, output.stdout())?;
        writeln!(output.stdout())?;
        output.heading(
            "Presets:",
            format_args!(" {}", capabilities.presets.join(", ")),
        )?;
        output.heading(
            "Spaces:",
            format_args!(" {}", capabilities.spaces.join(", ")),
        )?;
        output.heading(
            "Targets:",
            format_args!(" {}", capabilities.targets.join(", ")),
        )
    }
}

fn values<T: ValueEnum>() -> Vec<String> {
    let mut values: Vec<_> = T::value_variants()
        .iter()
        .filter_map(T::to_possible_value)
        .filter(|value| !value.is_hide_set())
        .map(|value| value.get_name().to_owned())
        .collect();
    values.sort_unstable();
    values
}

fn table(formats: &[Format], out: &mut impl Write) -> io::Result<()> {
    let id_width = formats
        .iter()
        .map(|format| format.id.len())
        .max()
        .unwrap_or(0)
        .max(2);
    let name_width = formats
        .iter()
        .map(|format| format.name.len())
        .max()
        .unwrap_or(0)
        .max(4);
    writeln!(
        out,
        "  {:id_width$}  {:name_width$}  EXTENSIONS",
        "ID", "NAME"
    )?;
    for Format {
        id,
        name,
        extensions,
    } in formats
    {
        writeln!(
            out,
            "  {id:id_width$}  {name:name_width$}  {}",
            extensions.join(", ")
        )?;
    }
    Ok(())
}
