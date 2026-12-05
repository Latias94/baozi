#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use std::{env, thread};

use baozi::export::UsdEncoding;
use baozi::{AssetPath, ExportedAssets};
use rawzip::{CompressionMethod, ZipArchive};
use semantic_oracle::cohort::{GltfLayout, build_downstream_cohort};
use serde_json::Value;

#[test]
fn openusd_validates_the_complete_cohort() {
    let checker = executable("BAOZI_USDCHECKER", "usdchecker");
    let cat = executable("BAOZI_USDCAT", "usdcat");
    let (Some(checker), Some(cat)) = (checker, cat) else {
        unavailable(
            "BAOZI_REQUIRE_USDCHECKER",
            "usdchecker and usdcat are required (BAOZI_USDCHECKER / BAOZI_USDCAT or PATH)",
        );
        return;
    };
    let scratch = Scratch::new();
    let version = scratch.run(Command::new(&checker).arg("--version"));
    eprintln!("usdchecker: {}", output_text(&version).trim());

    let negative = scratch.0.join("missing-metadata.usda");
    fs::write(&negative, "#usda 1.0\ndef Xform \"Root\" {}\n").unwrap();
    let load = scratch.run(Command::new(&cat).arg("--loadOnly").arg(&negative));
    assert!(load.status.success(), "{}", output_text(&load));
    let strict = scratch.run(Command::new(&checker).arg("--strict").arg(&negative));
    let diagnostics = output_text(&strict);
    assert!(
        strict.status.code().is_some_and(|code| code != 0)
            && diagnostics.to_lowercase().contains("metersperunit"),
        "usdchecker must reject a readable stage missing metadata: {diagnostics}"
    );

    let cohort = build_downstream_cohort();
    let mut results = Vec::new();
    let mut arkit = 0;
    let mut packages = 0;
    assert_eq!(cohort.usd_cells().count(), 18);
    for (source, cell) in cohort.usd_cells() {
        let dir = scratch.0.join(&cell.case_id);
        let (assets, _) = source.export_usd(cell.encoding).unwrap();
        let file = write_assets(&dir, &assets);
        for (tool, option) in [(&cat, "--loadOnly"), (&checker, "--strict")] {
            let output = scratch.run(Command::new(tool).arg(option).arg(&file));
            results.push((format!("{} {option}", cell.case_id), output));
        }
        if cell.arkit_eligible {
            let output = scratch.run(Command::new(&checker).arg("--arkit").arg(&file));
            results.push((format!("{} --arkit", cell.case_id), output));
            arkit += 1;
        }
        if cell.encoding == UsdEncoding::Usdz {
            verify_usdz(&scratch, &cat, &dir, &assets, cell.expected_texture_count);
            packages += 1;
        }
    }
    assert_eq!((arkit, packages), (5, 6));
    let failures: Vec<_> = results
        .iter()
        .filter(|(_, output)| !output.status.success())
        .map(|(case, output)| format!("{case}: {}", output_text(output)))
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    eprintln!("USD: 18/18 loads, 18/18 strict, {arkit}/5 ARKit, {packages}/6 USDZ, 1 negative");
}

fn verify_usdz(
    scratch: &Scratch,
    cat: &Path,
    dir: &Path,
    assets: &ExportedAssets,
    expected_textures: usize,
) {
    let case = &assets.primary_name;
    let archive = ZipArchive::from_slice(&assets.primary).unwrap();
    let mut names = BTreeSet::new();
    let mut root = None;
    for header in archive.entries() {
        let header = header.unwrap();
        let entry = archive.get_entry(header.wayfinder()).unwrap();
        let local = entry.local_header();
        let path = header.file_path();
        let name = std::str::from_utf8(path.as_ref()).unwrap();
        assert!(names.insert(name.to_owned()), "{case}: duplicate {name}");
        assert_eq!(path.as_ref(), local.file_path().as_ref(), "{case}: {name}");
        assert_eq!(header.compression_method(), CompressionMethod::STORE);
        assert_eq!(local.compression_method(), CompressionMethod::STORE);
        assert_eq!(entry.compressed_data_range().0 % 64, 0, "{case}: {name}");
        if header.local_header_offset() == 0 {
            assert!(root.is_none(), "{case}: duplicate first entry");
            root = Some((name.to_owned(), entry.data()));
        }
    }
    let (root_name, layer) = root.expect("USDZ must start with a USD layer");
    let extension = Path::new(&root_name).extension().and_then(|s| s.to_str());
    assert!(
        matches!(extension, Some("usd" | "usda" | "usdc"))
            && (layer.starts_with(b"PXR-USDC") || layer.starts_with(b"#usda ")),
        "{case}: invalid first entry {root_name}"
    );
    let layer_path = dir.join("root.usd");
    fs::write(&layer_path, layer).unwrap();
    let output = scratch.run(Command::new(cat).arg(layer_path));
    assert!(output.status.success(), "{case}: {}", output_text(&output));
    let usda = String::from_utf8(output.stdout).unwrap();
    let root_path = AssetPath::new(&root_name).unwrap();
    let mut textures = BTreeSet::new();
    for line in usda.lines().map(str::trim_start) {
        if let Some(binding) = line.strip_prefix("asset inputs:file ") {
            let reference = binding
                .split_once('@')
                .and_then(|(_, tail)| tail.split_once('@'))
                .expect("authored USD texture has an asset path")
                .0;
            let resolved = root_path.resolve_from_file(reference).unwrap();
            assert!(
                names.contains(resolved.as_str()),
                "{case}: missing packaged texture {reference}"
            );
            textures.insert(resolved.as_str().to_owned());
        }
    }
    assert_eq!(textures.len(), expected_textures, "{case}: {textures:?}");
}

#[test]
fn khronos_validates_all_three_gltf_layouts() {
    let node = executable("BAOZI_NODE", "node");
    let module = env::var_os("BAOZI_GLTF_VALIDATOR")
        .map(PathBuf::from)
        .and_then(|path| path.canonicalize().ok())
        .filter(|path| path.join("package.json").is_file());
    let (Some(node), Some(module)) = (node, module) else {
        unavailable(
            "BAOZI_REQUIRE_GLTF_VALIDATOR",
            "node and a gltf-validator module directory in BAOZI_GLTF_VALIDATOR are required",
        );
        return;
    };

    let scratch = Scratch::new();
    let cohort = build_downstream_cohort();
    let mut count = 0;
    let mut version = None;
    for source in cohort.sources {
        for layout in [GltfLayout::Glb, GltfLayout::Embedded, GltfLayout::Separate] {
            let case = format!("{}-{layout:?}", source.case_id);
            let (assets, _) = source.export_gltf(layout).unwrap();
            let file = write_assets(&scratch.0.join(&case), &assets);
            let output = scratch.run(
                Command::new(&node)
                    .args(["-e", KHRONOS])
                    .arg(&module)
                    .arg(file),
            );
            assert!(output.status.success(), "{case}: {}", output_text(&output));
            let report: Value = serde_json::from_slice(&output.stdout).unwrap();
            let issues = &report["issues"];
            assert_eq!(issues["numErrors"], 0, "{case}: {issues:#}");
            assert!(
                issues["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|issue| issue["code"] != "IO_ERROR"),
                "{case}: {issues:#}"
            );
            let mut expected: Vec<_> = assets.sidecars.iter().map(|(name, _)| name).collect();
            expected.sort();
            assert_eq!(report["external"], serde_json::json!(expected), "{case}");
            version = report["version"].as_str().map(str::to_owned);
            count += 1;
        }
    }
    assert_eq!(count, 18);
    eprintln!("gltf-validator {}: {count}/18", version.unwrap());
}

const KHRONOS: &str = r#"
const fs = require('node:fs');
const path = require('node:path');
const [moduleDir, file] = process.argv.slice(1);
const validator = require(moduleDir);
const root = fs.realpathSync(path.dirname(file));
const external = new Set();
function insideRoot(file) {
  const relative = path.relative(root, file);
  if (!relative || relative === '..' || relative.startsWith('..' + path.sep) || path.isAbsolute(relative)) {
    throw new Error('Resource escapes ' + root + ': ' + file);
  }
  return relative.split(path.sep).join('/');
}
validator.validateBytes(new Uint8Array(fs.readFileSync(file)), {
  uri: path.basename(file),
  maxIssues: 0,
  externalResourceFunction: async uri => {
    const name = decodeURIComponent(uri);
    if (/[:\\?#]/.test(name) || path.isAbsolute(name)) throw new Error('Non-local resource: ' + uri);
    const candidate = path.resolve(root, name);
    insideRoot(candidate);
    const resolved = fs.realpathSync(candidate);
    insideRoot(resolved);
    const bytes = await fs.promises.readFile(resolved);
    external.add(insideRoot(candidate));
    // Copy the Buffer so the backing ArrayBuffer is exactly the sidecar length.
    return new Uint8Array(bytes);
  }
}).then(report => {
  console.log(JSON.stringify({version: report.validatorVersion, issues: report.issues, external: [...external].sort()}));
}).catch(error => { console.error(error); process.exitCode = 1; });
"#;

fn write_assets(dir: &Path, assets: &ExportedAssets) -> PathBuf {
    fs::create_dir(dir).unwrap();
    let primary = dir.join(&assets.primary_name);
    fs::write(&primary, &assets.primary).unwrap();
    for (name, bytes) in &assets.sidecars {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    primary
}

fn executable(variable: &str, name: &str) -> Option<PathBuf> {
    let file = |name: OsString| {
        let path = PathBuf::from(name);
        if !env::consts::EXE_EXTENSION.is_empty() && path.extension().is_none() {
            path.with_extension(env::consts::EXE_EXTENSION)
        } else {
            path
        }
    };
    if let Some(path) = env::var_os(variable) {
        return file(path)
            .canonicalize()
            .ok()
            .filter(|path| is_executable(path));
    }
    let name = file(name.into());
    env::split_paths(&env::var_os("PATH")?)
        .map(|dir| dir.join(&name))
        .find(|path| is_executable(path))
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return false;
        }
    }
    metadata.is_file()
}

fn unavailable(require: &str, reason: &str) {
    assert_ne!(
        env::var(require).as_deref(),
        Ok("1"),
        "{require}=1: {reason}"
    );
    eprintln!("Skipping external validator: {reason}");
}

fn output_text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = env::temp_dir().join(format!(
                "baozi-downstream-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("create {}: {error}", path.display()),
            }
        }
    }

    fn run(&self, command: &mut Command) -> Output {
        // Files allow us to poll the process without blocking on full output pipes.
        let stdout = self.0.join("stdout");
        let stderr = self.0.join("stderr");
        let mut child = command
            .stdout(File::create(&stdout).unwrap())
            .stderr(File::create(&stderr).unwrap())
            .spawn()
            .unwrap_or_else(|error| panic!("start {command:?}: {error}"));
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                return Output {
                    status,
                    stdout: fs::read(stdout).unwrap(),
                    stderr: fs::read(stderr).unwrap(),
                };
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                child.wait().unwrap();
                panic!("timed out running {command:?}");
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
