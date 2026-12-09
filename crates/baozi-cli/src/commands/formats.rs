//! List the formats registered at runtime and the available conversion options.

use std::io::{self, Write};

use baozi::session::registry::{FormatCapabilities, FormatCapability};
use baozi::{Exporter, Importer};
use clap::ValueEnum;

use crate::cli::{EngineTarget, Preset, Space};
use crate::output::OutputContext;

pub(super) fn capabilities() -> FormatCapabilities {
    let mut capabilities = FormatCapabilities::new(
        Importer::default().registry(),
        Exporter::default().registry(),
    );
    capabilities.presets = values::<Preset>();
    capabilities.spaces = values::<Space>();
    capabilities.targets = values::<EngineTarget>();
    capabilities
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

pub(super) fn run(json: bool, output: &mut OutputContext) -> io::Result<()> {
    if !json && output.quiet() {
        return Ok(());
    }
    let capabilities = capabilities();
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

fn table(formats: &[FormatCapability], out: &mut impl Write) -> io::Result<()> {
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
    for FormatCapability {
        id,
        name,
        extensions,
        ..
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
