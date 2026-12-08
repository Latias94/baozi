//! Present the operation registry, standard BZI modules, and format capabilities.

use std::collections::BTreeSet;
use std::error::Error;
use std::io::{self, Write};

use baozi::model::recipe::text::{BuiltinModuleResolver, ModuleResolver};
use baozi::session::{SessionError, SessionErrorKind, registry};
use serde::Serialize;
use serde_json::{Value, json};

use super::{Outcome, formats};
use crate::cli::{DescribeArgs, RegistryCategory};
use crate::output::OutputContext;
use crate::session_support::error_report;

pub(super) fn run(
    args: DescribeArgs,
    output: &mut OutputContext,
) -> Result<Outcome, Box<dyn Error>> {
    const FASTENERS: (&str, &str) = ("std/fasteners", "iso");
    const PROFILES: (&str, &str) = ("std/profiles", "prof");
    match args.topic.as_deref() {
        Some("primer") if args.category.is_some() => {
            output.error("--category cannot be used with describe primer");
            return Ok(Outcome::UsageError);
        }
        Some("formats") => {
            if args.category.is_some() {
                output.error("--category cannot be used with describe formats");
                return Ok(Outcome::UsageError);
            }
            formats::run(args.json, output)?;
            return Ok(Outcome::Success);
        }
        Some("std") => return describe_modules(&[FASTENERS, PROFILES], &args, output),
        Some("std/fasteners") => return describe_modules(&[FASTENERS], &args, output),
        Some("std/profiles") => return describe_modules(&[PROFILES], &args, output),
        _ => {}
    }

    let description = match describe_registry(args.topic.as_deref(), args.category) {
        Ok(description) => description,
        Err(error) => return report_error(&error, args.json, output),
    };
    if args.json {
        output.json(&description)?;
    } else if !output.quiet() {
        write_registry(&description, &args, output)?;
    }
    Ok(Outcome::Success)
}

fn describe_registry(
    topic: Option<&str>,
    category: Option<RegistryCategory>,
) -> Result<Value, SessionError> {
    let mut description = registry::describe(topic)?;
    if let Some(category) = category {
        let key = category.key();
        let operations = description[key].take();
        if topic.is_some() && operations.as_array().is_some_and(Vec::is_empty) {
            return Err(SessionError::new(
                SessionErrorKind::NotFound,
                format!("operation not found in {key}"),
            ));
        }
        description = json!({ key: operations });
    }
    Ok(description)
}

fn write_registry(
    description: &Value,
    args: &DescribeArgs,
    output: &mut OutputContext,
) -> io::Result<()> {
    if let Some(primer) = description["primer"].as_str() {
        return output.stdout().write_all(primer.as_bytes());
    }
    let index = args.topic.is_none();
    let mut wrote_section = false;
    if index && args.category.is_none() {
        output.heading("Topics", "")?;
        for (name, summary) in [
            ("primer", "BZI modeling syntax and the CLI and MCP workflow"),
            (
                "formats",
                "Supported file formats, presets, coordinate spaces, and engine targets",
            ),
            ("std", "Built-in BZI modules"),
            ("std/fasteners", "Metric fastener geometry and dimensions"),
            ("std/profiles", "Common mechanical profiles"),
        ] {
            writeln!(output.stdout(), "  {name:13}  {summary}")?;
        }
        wrote_section = true;
    }
    for (category, section, label) in [
        (RegistryCategory::Tools, "MCP tools", "MCP tool"),
        (
            RegistryCategory::EditOps,
            "Edit operations",
            "Edit operation",
        ),
        (
            RegistryCategory::NodeOps,
            "Modeling operations",
            "Modeling operation",
        ),
    ] {
        let Some(operations) = description[category.key()]
            .as_array()
            .filter(|ops| !ops.is_empty())
        else {
            continue;
        };
        if wrote_section {
            writeln!(output.stdout())?;
        }
        if index {
            output.heading(section, "")?;
            write_index(operations, output.stdout())?;
        } else {
            for operation in operations {
                write_operation(operation, label, output)?;
            }
        }
        wrote_section = true;
    }
    if index {
        writeln!(
            output.stdout(),
            "\nRun `baozi describe <TOPIC>` for details, or add `--json` for full schemas."
        )?;
    }
    Ok(())
}

fn write_index(operations: &[Value], out: &mut impl Write) -> io::Result<()> {
    let mut entries: Vec<_> = operations
        .iter()
        .filter_map(|op| Some((op["name"].as_str()?, op["description"].as_str()?)))
        .collect();
    entries.sort_unstable_by_key(|&(name, _)| name);
    let width = entries
        .iter()
        .map(|(name, _)| name.len())
        .max()
        .unwrap_or(0);
    for (name, summary) in entries {
        writeln!(out, "  {name:width$}  {summary}")?;
    }
    Ok(())
}

fn write_operation(
    operation: &Value,
    category: &str,
    output: &mut OutputContext,
) -> io::Result<()> {
    let name = operation["name"].as_str().expect("registry operation name");
    let summary = operation["description"]
        .as_str()
        .expect("registry operation description");
    output.heading(name, format_args!(" ({category})"))?;
    writeln!(output.stdout(), "{summary}")?;
    if let Some(fields) = operation["fields"]
        .as_array()
        .filter(|fields| !fields.is_empty())
    {
        writeln!(output.stdout())?;
        output.heading("Fields", "")?;
        let out = output.stdout();
        for field in fields {
            let path = field["path"].as_str().expect("registry field path");
            let dimension = field["dimension"]
                .as_str()
                .expect("registry field dimension");
            let types = field_types(&operation["schema"], path, dimension);
            let units = match dimension {
                "length_meters" => " (m)",
                "angle_degrees" => " (degrees)",
                _ => "",
            };
            let required = if field["required"] == true {
                "required"
            } else {
                "optional"
            };
            let nullable = if field["nullable"] == true {
                ", nullable"
            } else {
                ""
            };
            write!(out, "  {path}  {types}{units} [{required}{nullable}]")?;
            if let Some(values) = field["values"]
                .as_array()
                .filter(|values| !values.is_empty())
            {
                let values = values.iter().filter_map(Value::as_str).collect::<Vec<_>>();
                write!(out, "  {}", values.join(", "))?;
            }
            writeln!(out)?;
        }
    }
    if let Some(example) = operation
        .get("example")
        .filter(|example| !example.is_null())
    {
        writeln!(output.stdout())?;
        output.heading("Example", "")?;
        writeln!(output.stdout(), "  {example}")?;
    }
    Ok(())
}

fn field_types(schema: &Value, field: &str, dimension: &str) -> String {
    let properties =
        std::iter::once(schema).chain(schema["oneOf"].as_array().into_iter().flatten());
    let mut types = BTreeSet::new();
    for schema in properties {
        collect_types(&schema["properties"][field], &mut types);
    }
    if types.is_empty() {
        types.insert(match dimension {
            "length_meters" | "angle_degrees" | "unitless" => "number",
            "count" => "integer",
            "text" => "string",
            "boolean" => "boolean",
            _ => "value",
        });
    }
    types.into_iter().collect::<Vec<_>>().join(" | ")
}

fn collect_types<'a>(schema: &'a Value, types: &mut BTreeSet<&'a str>) {
    if let Some(kind) = schema["type"].as_str() {
        if kind != "null" {
            types.insert(kind);
        }
    } else if let Some(reference) = schema["$ref"].as_str() {
        types.insert(reference.trim_start_matches("#/$defs/"));
    } else if let Some(alternatives) = schema["anyOf"]
        .as_array()
        .or_else(|| schema["oneOf"].as_array())
    {
        for alternative in alternatives {
            collect_types(alternative, types);
        }
    }
}

fn describe_modules(
    topics: &[(&str, &str)],
    args: &DescribeArgs,
    output: &mut OutputContext,
) -> Result<Outcome, Box<dyn Error>> {
    if args.category.is_some() {
        let error = SessionError::new(
            SessionErrorKind::InvalidRequest,
            "--category applies to registry topics",
        );
        return report_error(&error, args.json, output);
    }
    let modules = topics
        .iter()
        .map(|&(name, alias)| StandardModule::load(name, alias))
        .collect::<Result<Vec<_>, _>>();
    let modules = match modules {
        Ok(modules) => modules,
        Err(error) => return report_error(&error, args.json, output),
    };
    if args.json {
        output.json(&json!({ "modules": modules }))?;
    } else if !output.quiet() {
        for (index, module) in modules.iter().enumerate() {
            if index != 0 {
                writeln!(output.stdout())?;
            }
            output.heading(module.name, "")?;
            writeln!(output.stdout(), "  {}", module.import)?;
            for export in &module.exports {
                writeln!(output.stdout(), "  {export}")?;
            }
        }
    }
    Ok(Outcome::Success)
}

#[derive(Serialize)]
struct StandardModule<'a> {
    name: &'a str,
    import: String,
    exports: Vec<String>,
}

impl<'a> StandardModule<'a> {
    fn load(name: &'a str, alias: &str) -> Result<Self, SessionError> {
        let source = BuiltinModuleResolver
            .load(name)
            .map_err(|error| SessionError::new(SessionErrorKind::InvalidRequest, error))?;
        // Embedded modules put each top-level export's signature on one line.
        let exports = source
            .lines()
            .filter_map(|line| {
                let delimiter = if line.starts_with("fn ") || line.starts_with("part ") {
                    " {"
                } else if line.starts_with("let ") {
                    " ="
                } else {
                    return None;
                };
                line.split_once(delimiter)
                    .map(|(signature, _)| signature.to_owned())
            })
            .collect();
        Ok(Self {
            name,
            import: format!("use \"{name}\" as {alias}"),
            exports,
        })
    }
}

fn report_error(
    error: &SessionError,
    json: bool,
    output: &mut OutputContext,
) -> Result<Outcome, Box<dyn Error>> {
    if json {
        output.json(&error_report(error, None))?;
    } else {
        output.error(error);
    }
    Ok(Outcome::Failed)
}
