use baozi_model::recipe::text::BuiltinModuleResolver;
use serde::Serialize;
use serde_json::{Value, json};

use crate::SessionError;
use crate::error::invalid;

const STANDARD_MODULES: [(&str, &str); 3] = [
    ("std/fasteners", "iso"),
    ("std/humanoid", "h"),
    ("std/profiles", "prof"),
];

#[derive(Serialize)]
struct StandardModule {
    name: &'static str,
    import: String,
    exports: Vec<&'static str>,
}

pub(super) fn describe(topic: &str) -> Option<Result<Value, SessionError>> {
    let modules = if topic == "std" {
        &STANDARD_MODULES[..]
    } else {
        std::slice::from_ref(STANDARD_MODULES.iter().find(|(name, _)| *name == topic)?)
    };
    let modules = modules
        .iter()
        .map(|&(name, alias)| {
            Ok(StandardModule {
                name,
                import: format!("use \"{name}\" as {alias}"),
                exports: BuiltinModuleResolver
                    .export_signatures(name)
                    .map_err(invalid)?,
            })
        })
        .collect::<Result<Vec<_>, _>>();
    Some(modules.map(|modules| json!({ "modules": modules })))
}
