use std::{
    collections::{HashMap, HashSet},
    env,
    ffi::OsString,
    fs,
    path::Path,
};

use syn::{
    Ident, LitStr, Token,
    ext::IdentExt,
    parse::{ParseStream, Parser},
};
use toml_edit::{Document, Item, Table, TableLike};

const DEPENDENCY_KINDS: [&str; 2] = ["dependencies", "dev-dependencies"];
const MAX_CFG_DEPTH: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Package {
    Eval,
    Facade,
}

pub(super) fn evaluator() -> Option<(String, Package)> {
    let directory = env::var_os("CARGO_MANIFEST_DIR")?;
    let directory = Path::new(&directory);
    let manifest = read_manifest(directory)?;
    let environment = Environment::from_vars(env::vars_os());
    let workspace = read_workspace_manifest(directory, &manifest, &environment);
    let (alias, package) = find_evaluator(&manifest, workspace.as_deref(), &environment)?;
    Some((alias.to_owned(), package))
}

fn read_manifest(directory: &Path) -> Option<Document<String>> {
    Document::parse(fs::read_to_string(directory.join("Cargo.toml")).ok()?).ok()
}

fn read_workspace_manifest(
    directory: &Path,
    manifest: &Table,
    environment: &Environment,
) -> Option<Document<String>> {
    if manifest.contains_key("workspace") {
        return None;
    }
    let inherits_dependencies = DEPENDENCY_KINDS.into_iter().any(|kind| {
        dependency_table(manifest, kind)
            .into_iter()
            .chain(target_dependency_tables(manifest, kind, environment))
            .flat_map(|table| table.iter())
            .any(|(alias, spec)| inherits(spec) && environment.dependency_enabled(alias, spec))
    });
    if !inherits_dependencies {
        return None;
    }
    if let Some(path) = manifest
        .get("package")
        .and_then(|package| package.get("workspace"))
        .and_then(Item::as_str)
    {
        return read_manifest(&directory.join(path));
    }
    directory
        .ancestors()
        .skip(1)
        .filter_map(read_manifest)
        .find(|manifest| manifest.contains_key("workspace"))
}

fn find_evaluator<'a>(
    manifest: &'a Table,
    workspace: Option<&Table>,
    environment: &Environment,
) -> Option<(&'a str, Package)> {
    let own_package = manifest.get("package")?.get("name")?.as_str()?;
    if own_package == "baozi-eval" {
        return Some((own_package, Package::Eval));
    }
    let own_facade = (own_package == "baozi").then_some((own_package, Package::Facade));
    let inherited = manifest
        .get("workspace")
        .or_else(|| workspace?.get("workspace"))
        .and_then(|workspace| workspace.get("dependencies"));
    for kind in DEPENDENCY_KINDS {
        let direct = find_in(dependency_table(manifest, kind), inherited, environment);
        if matches!(direct, Some((_, Package::Eval))) {
            return direct;
        }
        if let Some(candidate) = own_facade.or(direct).or_else(|| {
            find_in(
                target_dependency_tables(manifest, kind, environment),
                inherited,
                environment,
            )
        }) {
            return Some(candidate);
        }
    }
    None
}

fn find_in<'a>(
    tables: impl IntoIterator<Item = &'a dyn TableLike>,
    inherited: Option<&Item>,
    environment: &Environment,
) -> Option<(&'a str, Package)> {
    let mut facade = None;
    for (alias, member) in tables.into_iter().flat_map(|table| table.iter()) {
        let spec = if inherits(member) {
            let Some(spec) = inherited.and_then(|table| table.get(alias)) else {
                continue;
            };
            spec
        } else {
            member
        };
        let name = spec.get("package").and_then(Item::as_str).unwrap_or(alias);
        if !matches!(name, "baozi-eval" | "baozi") || !environment.dependency_enabled(alias, member)
        {
            continue;
        }
        if name == "baozi-eval" {
            return Some((alias, Package::Eval));
        }
        facade.get_or_insert((alias, Package::Facade));
    }
    facade
}

fn inherits(spec: &Item) -> bool {
    spec.get("workspace").and_then(Item::as_bool) == Some(true)
}

fn dependency_table<'a>(manifest: &'a Table, kind: &str) -> Option<&'a dyn TableLike> {
    manifest.get(kind)?.as_table_like()
}

fn target_dependency_tables<'a>(
    manifest: &'a Table,
    kind: &str,
    environment: &Environment,
) -> impl Iterator<Item = &'a dyn TableLike> {
    manifest
        .get("target")
        .and_then(Item::as_table_like)
        .into_iter()
        .flat_map(|table| table.iter())
        .filter_map(move |(platform, target)| {
            let table = target.get(kind)?.as_table_like()?;
            environment.matches_target(platform).then_some(table)
        })
}

#[derive(Default)]
struct Environment {
    features: HashSet<String>,
    cfg: HashMap<String, String>,
    target: Option<String>,
}

impl Environment {
    fn from_vars(variables: impl IntoIterator<Item = (OsString, OsString)>) -> Self {
        let mut environment = Self::default();
        for (name, value) in variables {
            let Some(name) = name.to_str() else {
                continue;
            };
            if let Some(feature) = name.strip_prefix("CARGO_FEATURE_") {
                environment.features.insert(feature.to_owned());
            } else if name == "TARGET" {
                environment.target = value.into_string().ok();
            } else if let Some(cfg) = name.strip_prefix("CARGO_CFG_")
                && cfg != "FEATURE"
                && let Ok(value) = value.into_string()
            {
                environment.cfg.insert(cfg.to_owned(), value);
            }
        }
        environment
    }

    fn dependency_enabled(&self, alias: &str, member: &Item) -> bool {
        member.get("optional").and_then(Item::as_bool) != Some(true)
            || self.features.contains(&cargo_env_key(alias))
    }

    fn matches_target(&self, platform: &str) -> bool {
        if let Some(expression) = platform
            .strip_prefix("cfg(")
            .and_then(|text| text.strip_suffix(')'))
        {
            let parser = |input: ParseStream<'_>| self.cfg_matches(input, 0);
            parser.parse_str(expression).ok().flatten() == Some(true)
        } else {
            self.target.as_deref() == Some(platform)
        }
    }

    fn cfg_matches(&self, input: ParseStream<'_>, depth: usize) -> syn::Result<Option<bool>> {
        if depth >= MAX_CFG_DEPTH {
            return Err(input.error("target cfg is nested too deeply"));
        }
        let name = input.call(Ident::parse_any)?.to_string();
        match name.as_str() {
            "all" | "any" | "not" => {
                let children;
                syn::parenthesized!(children in input);
                if name == "not" {
                    let matched = self.cfg_matches(&children, depth + 1)?;
                    if !children.is_empty() {
                        return Err(children.error("expected one cfg predicate"));
                    }
                    return Ok(matched.map(|matched| !matched));
                }
                let identity = name == "all";
                let mut matched = Some(identity);
                while !children.is_empty() {
                    let term = self.cfg_matches(&children, depth + 1)?;
                    if term == Some(!identity) || matched == Some(identity) {
                        matched = term;
                    }
                    if !children.is_empty() {
                        children.parse::<Token![,]>()?;
                    }
                }
                Ok(matched)
            }
            "true" if !input.peek(Token![=]) => Ok(Some(true)),
            "false" if !input.peek(Token![=]) => Ok(Some(false)),
            _ => {
                let name = name.strip_prefix("r#").unwrap_or(&name);
                let value = if input.peek(Token![=]) {
                    input.parse::<Token![=]>()?;
                    Some(input.parse::<LitStr>()?.value())
                } else {
                    None
                };
                if self.cfg.is_empty() || name == "feature" {
                    return Ok(None);
                }
                let matched = self.cfg.get(&cargo_env_key(name)).is_some_and(|actual| {
                    value.as_ref().map_or_else(
                        || actual.is_empty(),
                        |value| actual.split(',').any(|entry| entry == value.as_str()),
                    )
                });
                Ok(Some(matched))
            }
        }
    }
}

fn cargo_env_key(name: &str) -> String {
    name.to_uppercase().replace('-', "_")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment<const N: usize>(vars: [(&str, &str); N]) -> Environment {
        Environment::from_vars(
            vars.into_iter()
                .map(|(key, value)| (key.into(), value.into())),
        )
    }

    #[test]
    fn normal_facade_wins_over_a_dev_evaluator() {
        let manifest: Document<String> = r#"
            [package]
            name = "consumer"

            [dependencies]
            engine = { package = "baozi", version = "0.1", features = ["eval-derive"] }

            [dev-dependencies]
            baozi-eval = { version = "0.1", features = ["derive"] }
        "#
        .parse()
        .unwrap();
        assert_eq!(
            find_evaluator(&manifest, None, &Environment::default()),
            Some(("engine", Package::Facade))
        );
    }

    #[test]
    fn normal_evaluator_wins_over_the_normal_facade_and_a_dev_alias() {
        let manifest: Document<String> = r#"
            [package]
            name = "consumer"

            [dependencies]
            baozi = { version = "0.1", features = ["eval-derive"] }
            layout = { package = "baozi-eval", version = "0.1", features = ["derive"] }

            [target.'cfg(unix)'.dev-dependencies]
            eval_for_tests = { package = "baozi-eval", version = "0.2" }
        "#
        .parse()
        .unwrap();
        assert_eq!(
            find_evaluator(&manifest, None, &environment([("CARGO_CFG_UNIX", "")])),
            Some(("layout", Package::Eval))
        );
    }

    #[test]
    fn target_normal_dependency_keeps_its_workspace_alias() {
        let manifest: Document<String> = r#"
            [package]
            name = "consumer"

            [target.'cfg(unix)'.dependencies]
            engine-layout = { workspace = true, features = ["derive"] }

            [dev-dependencies]
            eval_for_tests = { package = "baozi-eval", version = "0.2" }
        "#
        .parse()
        .unwrap();
        let workspace: Document<String> = r#"
            [workspace.dependencies]
            engine-layout = { package = "baozi-eval", version = "0.1", default-features = false }
        "#
        .parse()
        .unwrap();
        assert_eq!(
            find_evaluator(
                &manifest,
                Some(&workspace),
                &environment([("CARGO_CFG_UNIX", "")]),
            ),
            Some(("engine-layout", Package::Eval))
        );
    }

    #[test]
    fn dev_fallback_prefers_the_evaluator_over_the_facade() {
        let manifest: Document<String> = r#"
            [package]
            name = "consumer"

            [dev-dependencies]
            engine = { package = "baozi", version = "0.1" }
            eval_for_tests = { package = "baozi-eval", version = "0.1" }
        "#
        .parse()
        .unwrap();
        assert_eq!(
            find_evaluator(&manifest, None, &Environment::default()),
            Some(("eval_for_tests", Package::Eval))
        );
    }

    #[test]
    fn optional_workspace_dependency_requires_its_alias_feature() {
        let manifest: Document<String> = r#"
            [package]
            name = "consumer"

            [dependencies]
            engine-layout = { workspace = true, optional = true }
            facade = { package = "baozi", version = "0.1" }
        "#
        .parse()
        .unwrap();
        let workspace: Document<String> = r#"
            [workspace.dependencies]
            engine-layout = { package = "baozi-eval", version = "0.1" }
        "#
        .parse()
        .unwrap();
        for (variables, expected) in [
            (
                environment([("CARGO_FEATURE_BAOZI_EVAL", "1")]),
                ("facade", Package::Facade),
            ),
            (
                environment([("CARGO_FEATURE_ENGINE_LAYOUT", "1")]),
                ("engine-layout", Package::Eval),
            ),
        ] {
            assert_eq!(
                find_evaluator(&manifest, Some(&workspace), &variables),
                Some(expected)
            );
        }
    }

    #[test]
    fn unconditional_dependency_wins_before_matching_target_dependencies() {
        let manifest: Document<String> = r#"
            [package]
            name = "consumer"

            [target.'cfg(unix)'.dependencies]
            layout = { package = "baozi-eval", version = "0.1" }

            [dependencies]
            facade = { package = "baozi", version = "0.1", optional = true }
        "#
        .parse()
        .unwrap();
        assert_eq!(
            find_evaluator(&manifest, None, &environment([("CARGO_CFG_UNIX", "")])),
            Some(("layout", Package::Eval))
        );
        assert_eq!(
            find_evaluator(
                &manifest,
                None,
                &environment([("CARGO_CFG_UNIX", ""), ("CARGO_FEATURE_FACADE", "1")]),
            ),
            Some(("facade", Package::Facade))
        );
    }

    #[test]
    fn cfg_filters_architecture_flags_and_multi_value_predicates() {
        let manifest: Document<String> = r#"
            [package]
            name = "consumer"

            [target.'cfg(windows)'.dependencies]
            windows_layout = { package = "baozi-eval", version = "0.1" }

            [target.'cfg(target_arch = "x86_64")'.dependencies]
            x86_layout = { package = "baozi-eval", version = "0.1" }

            [target.'cfg(all(any(windows, target_family = "unix"), not(target_os = "windows"), target_arch = "aarch64",))'.dependencies]
            arm_layout = { package = "baozi-eval", version = "0.1" }

            [dev-dependencies]
            facade = { package = "baozi", version = "0.1" }
        "#
        .parse()
        .unwrap();
        let variables = environment([
            ("CARGO_CFG_UNIX", ""),
            ("CARGO_CFG_TARGET_ARCH", "aarch64"),
            ("CARGO_CFG_TARGET_OS", "linux"),
            ("CARGO_CFG_TARGET_FAMILY", "unix,wasm"),
        ]);
        assert_eq!(
            find_evaluator(&manifest, None, &variables),
            Some(("arm_layout", Package::Eval))
        );
        assert_eq!(
            find_evaluator(&manifest, None, &Environment::default()),
            Some(("facade", Package::Facade))
        );
    }

    #[test]
    fn target_triple_is_exact_and_missing_cfg_does_not_satisfy_negation() {
        let manifest: Document<String> = r#"
            [package]
            name = "consumer"

            [target.'cfg(not(windows))'.dependencies]
            negative = { package = "baozi-eval", version = "0.1" }

            [target.x86_64-unknown-linux-gnu.dependencies]
            linux = { package = "baozi-eval", version = "0.1" }

            [target.x86_64-pc-windows-msvc.dependencies]
            windows = { package = "baozi-eval", version = "0.1" }
        "#
        .parse()
        .unwrap();
        assert_eq!(
            find_evaluator(&manifest, None, &Environment::default()),
            None
        );
        assert_eq!(
            find_evaluator(
                &manifest,
                None,
                &environment([("TARGET", "x86_64-pc-windows-msvc")]),
            ),
            Some(("windows", Package::Eval))
        );
    }
}
