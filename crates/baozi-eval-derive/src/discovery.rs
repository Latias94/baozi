//! Resolves the crate path a derive expansion can use for Baozi evaluator types.
//!
//! Cargo dependency aliases name the linked crates. Manifest, feature, and target
//! data supply candidates when rustc's extern arguments are incomplete.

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
    let environment =
        Environment::from_build_inputs(&manifest, env::vars_os(), env::args_os().skip(1));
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
    // Only active inherited dependency rows require a separate workspace manifest.
    let inherits_dependencies = DEPENDENCY_KINDS.into_iter().any(|kind| {
        dependency_table(manifest, kind)
            .into_iter()
            .chain(target_dependency_tables(manifest, kind, environment).map(|(_, table)| table))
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
    // Prefer aliases supplied to rustc via --extern, then infer from the manifest.
    for require_extern in [true, false] {
        if require_extern && environment.externs.is_empty() {
            continue;
        }
        for kind in DEPENDENCY_KINDS {
            let direct = find_in(
                dependency_table(manifest, kind).map(|table| (true, table)),
                inherited,
                environment,
                require_extern,
            );
            if matches!(direct, Some((_, Package::Eval))) {
                return direct;
            }
            if let Some(candidate) = own_facade.or(direct).or_else(|| {
                find_in(
                    target_dependency_tables(manifest, kind, environment),
                    inherited,
                    environment,
                    require_extern,
                )
            }) {
                return Some(candidate);
            }
        }
    }
    None
}

fn find_in<'a>(
    tables: impl IntoIterator<Item = (bool, &'a dyn TableLike)>,
    inherited: Option<&Item>,
    environment: &Environment,
    require_extern: bool,
) -> Option<(&'a str, Package)> {
    let mut best = None;
    let dependencies = tables.into_iter().flat_map(|(confirmed, table)| {
        table
            .iter()
            .map(move |(alias, member)| (confirmed, alias, member))
    });
    for (confirmed, alias, member) in dependencies {
        // The workspace row supplies package identity. The member supplies the alias
        // and optional flag used for path generation and activation.
        let spec = if inherits(member) {
            let Some(spec) = inherited.and_then(|table| table.get(alias)) else {
                continue;
            };
            spec
        } else {
            member
        };
        let name = spec.get("package").and_then(Item::as_str).unwrap_or(alias);
        let package = match name {
            "baozi-eval" => Package::Eval,
            "baozi" => Package::Facade,
            _ => continue,
        };
        if (require_extern && !environment.has_extern(alias))
            || !environment.dependency_enabled(alias, member)
        {
            continue;
        }
        let rank = (confirmed, package == Package::Eval);
        let candidate = (alias, package);
        if rank == (true, true) {
            return Some(candidate);
        }
        if best.as_ref().is_none_or(|(previous, _)| rank > *previous) {
            best = Some((rank, candidate));
        }
    }
    best.map(|(_, candidate)| candidate)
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
) -> impl Iterator<Item = (bool, &'a dyn TableLike)> {
    manifest
        .get("target")
        .and_then(Item::as_table_like)
        .into_iter()
        .flat_map(|table| table.iter())
        .filter_map(move |(platform, target)| {
            let table = target.get(kind)?.as_table_like()?;
            match environment.matches_target(platform) {
                Some(false) => None,
                // Keep unknown targets eligible, ranked below confirmed tables.
                matched => Some((matched == Some(true), table)),
            }
        })
}

#[derive(Default)]
struct Environment {
    implicit_feature_keys: HashSet<String>,
    enabled_dependencies: HashSet<String>,
    externs: HashSet<String>,
    cfg: HashMap<String, String>,
    target: Option<String>,
}

impl Environment {
    fn from_build_inputs(
        manifest: &Table,
        variables: impl IntoIterator<Item = (OsString, OsString)>,
        rustc_arguments: impl IntoIterator<Item = OsString>,
    ) -> Self {
        let mut environment = Self::default();
        let mut features = HashSet::new();
        for (name, value) in variables {
            let Some(name) = name.to_str() else {
                continue;
            };
            if let Some(feature) = name.strip_prefix("CARGO_FEATURE_") {
                features.insert(feature.to_owned());
            } else if name == "TARGET" {
                environment.target = value.into_string().ok();
            } else if let Some(cfg) = name.strip_prefix("CARGO_CFG_")
                && cfg != "FEATURE"
                && let Ok(value) = value.into_string()
            {
                environment.cfg.insert(cfg.to_owned(), value);
            }
        }
        read_rustc_arguments(rustc_arguments, &mut features, &mut environment.externs);
        environment.enabled_dependencies = enabled_dependencies(manifest, &mut features);
        environment.implicit_feature_keys = features;
        environment
    }

    fn dependency_enabled(&self, alias: &str, member: &Item) -> bool {
        member.get("optional").and_then(Item::as_bool) != Some(true)
            || self.has_extern(alias)
            || self.enabled_dependencies.contains(alias)
            || self.implicit_feature_keys.contains(&cargo_env_key(alias))
    }

    fn has_extern(&self, alias: &str) -> bool {
        !self.externs.is_empty() && self.externs.contains(&alias.replace('-', "_"))
    }

    fn matches_target(&self, platform: &str) -> Option<bool> {
        if let Some(expression) = platform
            .strip_prefix("cfg(")
            .and_then(|text| text.strip_suffix(')'))
        {
            let parser = |input: ParseStream<'_>| self.cfg_matches(input, 0);
            parser.parse_str(expression).unwrap_or(Some(false))
        } else {
            self.target.as_deref().map(|target| target == platform)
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

fn read_rustc_arguments(
    arguments: impl IntoIterator<Item = OsString>,
    features: &mut HashSet<String>,
    externs: &mut HashSet<String>,
) {
    let mut arguments = arguments.into_iter();
    let use_rustc_features = features.is_empty();
    while let Some(argument) = arguments.next() {
        let Some(flag) = argument.to_str() else {
            continue;
        };
        let (option, inline) = flag
            .split_once('=')
            .map_or((flag, None), |(option, value)| (option, Some(value)));
        if !matches!(option, "--cfg" | "--extern") {
            continue;
        }
        let next;
        let value = if inline.is_none() {
            next = arguments.next();
            next.as_ref().and_then(|arg| arg.to_str())
        } else {
            inline
        };
        let Some(value) = value else {
            continue;
        };
        if option == "--extern" {
            let name = value.split_once('=').map_or(value, |(name, _)| name);
            let name = name.split_once(':').map_or(name, |(_, name)| name);
            externs.insert(name.to_owned());
        } else if use_rustc_features
            && let Some(feature) = value
                .strip_prefix("feature=\"")
                .and_then(|feature| feature.strip_suffix('"'))
        {
            features.insert(cargo_env_key(feature));
        }
    }
}

fn enabled_dependencies(manifest: &Table, feature_keys: &mut HashSet<String>) -> HashSet<String> {
    let mut enabled = HashSet::new();
    let Some(features) = manifest.get("features").and_then(Item::as_table_like) else {
        return enabled;
    };
    let mut pending: Vec<_> = features
        .iter()
        .filter_map(|(name, _)| feature_keys.contains(&cargo_env_key(name)).then_some(name))
        .collect();
    // Explicit features can share names with dependency aliases. Only unclaimed
    // feature keys may activate an implicit optional dependency by name.
    for feature in &pending {
        feature_keys.remove(&cargo_env_key(feature));
    }
    let mut visited = HashSet::new();
    while let Some(feature) = pending.pop() {
        if !visited.insert(feature) {
            continue;
        }
        let Some(entries) = features.get(feature).and_then(Item::as_array) else {
            enabled.insert(feature.to_owned());
            continue;
        };
        for entry in entries.iter().filter_map(|value| value.as_str()) {
            // Both `dep:alias` and `alias/feature` activate the dependency. A weak
            // `alias?/feature` entry only forwards a feature if the dependency is active.
            if let Some(alias) = entry.strip_prefix("dep:") {
                enabled.insert(alias.to_owned());
            } else if let Some((alias, _)) = entry.split_once('/') {
                if !alias.ends_with('?') {
                    enabled.insert(alias.to_owned());
                }
            } else {
                pending.push(entry);
            }
        }
    }
    enabled
}

fn cargo_env_key(name: &str) -> String {
    name.to_uppercase().replace('-', "_")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment<const N: usize>(manifest: &Table, vars: [(&str, &str); N]) -> Environment {
        Environment::from_build_inputs(
            manifest,
            vars.into_iter()
                .map(|(key, value)| (key.into(), value.into())),
            [],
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
            find_evaluator(
                &manifest,
                None,
                &environment(&manifest, [("CARGO_CFG_UNIX", "")]),
            ),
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
        for variables in [
            Environment::default(),
            environment(&manifest, [("CARGO_CFG_UNIX", "")]),
        ] {
            assert_eq!(
                find_evaluator(&manifest, Some(&workspace), &variables),
                Some(("engine-layout", Package::Eval))
            );
        }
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
                environment(&manifest, [("CARGO_FEATURE_BAOZI_EVAL", "1")]),
                ("facade", Package::Facade),
            ),
            (
                environment(&manifest, [("CARGO_FEATURE_ENGINE_LAYOUT", "1")]),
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
    fn optional_alias_follows_active_feature_dependencies() {
        let manifest: Document<String> = r#"
            [package]
            name = "consumer"

            [dependencies]
            engine-layout = { package = "baozi-eval", version = "0.1", optional = true }
            facade = { package = "baozi", version = "0.1" }

            [features]
            engine-layout = []
            mesh = ["dep:engine-layout"]
            scene = ["mesh"]
            scene-bundle = ["scene"]
            forward = ["engine-layout/derive"]
            weak = ["engine-layout?/derive"]
        "#
        .parse()
        .unwrap();
        let eval = ("engine-layout", Package::Eval);
        let facade = ("facade", Package::Facade);
        for (feature, expected) in [
            ("CARGO_FEATURE_MESH", eval),
            ("CARGO_FEATURE_SCENE_BUNDLE", eval),
            ("CARGO_FEATURE_FORWARD", eval),
            ("CARGO_FEATURE_WEAK", facade),
            ("CARGO_FEATURE_ENGINE_LAYOUT", facade),
        ] {
            assert_eq!(
                find_evaluator(&manifest, None, &environment(&manifest, [(feature, "1")])),
                Some(expected)
            );
        }
        let variables = Environment::from_build_inputs(
            &manifest,
            [],
            ["--cfg", r#"feature="scene-bundle""#].map(OsString::from),
        );
        assert_eq!(find_evaluator(&manifest, None, &variables), Some(eval));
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
            find_evaluator(
                &manifest,
                None,
                &environment(&manifest, [("CARGO_CFG_UNIX", "")]),
            ),
            Some(("layout", Package::Eval))
        );
        assert_eq!(
            find_evaluator(
                &manifest,
                None,
                &environment(&manifest, [("CARGO_FEATURE_FACADE", "1")]),
            ),
            Some(("facade", Package::Facade))
        );
        let variables = Environment::from_build_inputs(
            &manifest,
            [],
            [
                "--extern",
                "layout=liblayout.rlib",
                "--extern",
                "facade=libfacade.rlib",
            ]
            .map(OsString::from),
        );
        assert_eq!(
            find_evaluator(&manifest, None, &variables),
            Some(("facade", Package::Facade))
        );
    }

    #[test]
    fn rustc_extern_selects_the_linked_alias_without_target_cfg() {
        let manifest: Document<String> = r#"
            [package]
            name = "consumer"

            [target.'cfg(windows)'.dependencies]
            windows-layout = { package = "baozi-eval", version = "0.1" }

            [target.'cfg(unix)'.dependencies]
            unix-layout = { package = "baozi-eval", version = "0.1", optional = true }

            [features]
            layout = ["dep:unix-layout"]

            [dev-dependencies]
            test-layout = { package = "baozi-eval", version = "0.2" }
        "#
        .parse()
        .unwrap();
        for (argument, alias) in [
            ("--extern=unix_layout=liblayout.rlib", "unix-layout"),
            ("--extern=test_layout=liblayout.rlib", "test-layout"),
        ] {
            let variables = Environment::from_build_inputs(
                &manifest,
                [],
                ["--extern", "proc_macro", argument].map(OsString::from),
            );
            assert_eq!(
                find_evaluator(&manifest, None, &variables),
                Some((alias, Package::Eval))
            );
        }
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
        let variables = environment(
            &manifest,
            [
                ("CARGO_CFG_UNIX", ""),
                ("CARGO_CFG_TARGET_ARCH", "aarch64"),
                ("CARGO_CFG_TARGET_OS", "linux"),
                ("CARGO_CFG_TARGET_FAMILY", "unix,wasm"),
            ],
        );
        assert_eq!(
            find_evaluator(&manifest, None, &variables),
            Some(("arm_layout", Package::Eval))
        );
        assert_eq!(
            find_evaluator(&manifest, None, &Environment::default()),
            Some(("windows_layout", Package::Eval))
        );
    }

    #[test]
    fn exact_target_triple_takes_priority_over_unknown_cfg() {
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
            find_evaluator(
                &manifest,
                None,
                &environment(&manifest, [("TARGET", "x86_64-pc-windows-msvc")]),
            ),
            Some(("windows", Package::Eval))
        );
        assert_eq!(
            find_evaluator(
                &manifest,
                None,
                &environment(
                    &manifest,
                    [
                        ("TARGET", "aarch64-pc-windows-msvc"),
                        ("CARGO_CFG_WINDOWS", ""),
                    ],
                ),
            ),
            None
        );
    }
}
