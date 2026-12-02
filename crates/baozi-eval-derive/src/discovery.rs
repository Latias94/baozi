use std::{env, fs, path::Path};

use toml_edit::{Document, Item, Table, TableLike};

const DEPENDENCY_KINDS: [&str; 2] = ["dependencies", "dev-dependencies"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Package {
    Eval,
    Facade,
}

pub(super) fn evaluator() -> Option<(String, Package)> {
    let directory = env::var_os("CARGO_MANIFEST_DIR")?;
    let directory = Path::new(&directory);
    let manifest = read_manifest(directory)?;
    let workspace = read_workspace_manifest(directory, &manifest);
    let (alias, package) = find_evaluator(&manifest, workspace.as_deref())?;
    Some((alias.to_owned(), package))
}

fn read_manifest(directory: &Path) -> Option<Document<String>> {
    Document::parse(fs::read_to_string(directory.join("Cargo.toml")).ok()?).ok()
}

fn read_workspace_manifest(directory: &Path, manifest: &Table) -> Option<Document<String>> {
    let inherits_dependencies = DEPENDENCY_KINDS.into_iter().any(|kind| {
        dependency_tables(manifest, kind).any(|table| table.iter().any(|(_, spec)| inherits(spec)))
    });
    if manifest.contains_key("workspace") || !inherits_dependencies {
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
) -> Option<(&'a str, Package)> {
    let own_package = manifest.get("package")?.get("name")?.as_str();
    let inherited = manifest
        .get("workspace")
        .or_else(|| workspace?.get("workspace"))
        .and_then(|workspace| workspace.get("dependencies"));
    for kind in DEPENDENCY_KINDS {
        for (name, package) in [("baozi-eval", Package::Eval), ("baozi", Package::Facade)] {
            if own_package == Some(name) {
                return Some((name, package));
            }
            for (alias, spec) in dependency_tables(manifest, kind).flat_map(|table| table.iter()) {
                let spec = if inherits(spec) {
                    let Some(spec) = inherited.and_then(|table| table.get(alias)) else {
                        continue;
                    };
                    spec
                } else {
                    spec
                };
                if spec.get("package").and_then(Item::as_str).unwrap_or(alias) == name {
                    return Some((alias, package));
                }
            }
        }
    }
    None
}

fn inherits(spec: &Item) -> bool {
    spec.get("workspace").and_then(Item::as_bool) == Some(true)
}

fn dependency_tables<'a>(
    manifest: &'a Table,
    kind: &'static str,
) -> impl Iterator<Item = &'a dyn TableLike> {
    let targets = manifest
        .get("target")
        .and_then(Item::as_table_like)
        .into_iter()
        .flat_map(|table| table.iter());
    manifest
        .get(kind)
        .into_iter()
        .chain(targets.filter_map(move |(_, target)| target.get(kind)))
        .filter_map(Item::as_table_like)
}

#[cfg(test)]
mod tests {
    use super::*;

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
            find_evaluator(&manifest, None),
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
            find_evaluator(&manifest, None),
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
            find_evaluator(&manifest, Some(&workspace)),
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
            find_evaluator(&manifest, None),
            Some(("eval_for_tests", Package::Eval))
        );
    }
}
