#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use std::{env, thread};

use baozi::export::UsdEncoding;
use baozi::{AssetPath, ExportedAssets};
use rawzip::{CompressionMethod, ZipArchive};
use semantic_oracle::assert_export_losses;
use semantic_oracle::cohort::{GltfLayout, build_downstream_cohort};
use serde_json::Value;

#[test]
fn openusd_validates_the_complete_cohort() {
    let cohort = build_downstream_cohort();
    let cells: Vec<_> = cohort
        .usd_cells()
        .map(|(source, cell)| {
            let (assets, report) = source.export_usd(cell.encoding).unwrap();
            assert_export_losses(&report, cell.expected_loss_codes);
            source
                .verify_usd_reimport(cell, &assets)
                .unwrap_or_else(|error| panic!("{}: {error}", cell.case_id));
            (cell, assets)
        })
        .collect();
    let count = cells.len();
    let required_arkit = BTreeSet::from([
        "m2_procedural_packed.usdz",
        "textured_glb_asset.usdz",
        "obj_mtl_multi_material.usdz",
        "threemf_reflected_mm.usdz",
        "usda_instanced.usdz",
        "m4_strict_universal.usdz",
        "m4_full_showcase.usdz",
    ]);
    let eligible: BTreeSet<_> = cells
        .iter()
        .filter(|(cell, _)| cell.arkit_eligible)
        .map(|(cell, _)| cell.case_id.as_str())
        .collect();
    assert_eq!(eligible, required_arkit);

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
    let help = scratch.run(Command::new(&checker).arg("--help"));
    assert!(help.status.success(), "{}", output_text(&help));
    let supports_arkit = output_text(&help).contains("--arkit");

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

    let mut results = Vec::new();
    let mut arkit = BTreeSet::new();
    let mut packages = 0;
    for (cell, assets) in cells {
        let dir = scratch.0.join(&cell.case_id);
        let file = write_assets(&dir, &assets);
        for (tool, option) in [(&cat, "--loadOnly"), (&checker, "--strict")] {
            let output = scratch.run(Command::new(tool).arg(option).arg(&file));
            results.push((format!("{} {option}", cell.case_id), output));
        }
        if cell.arkit_eligible && supports_arkit {
            let output = scratch.run(
                Command::new(&checker)
                    .args(["--arkit", "--strict"])
                    .arg(&file),
            );
            if output.status.success() {
                assert!(arkit.insert(cell.case_id.as_str()));
            }
            results.push((format!("{} --arkit --strict", cell.case_id), output));
        }
        if cell.encoding == UsdEncoding::Usdz {
            verify_usdz(&scratch, &cat, &dir, &assets, cell.expected_texture_count);
            packages += 1;
        }
    }
    assert_eq!(packages, cohort.sources.len());
    if supports_arkit {
        assert_eq!(arkit, required_arkit);
        eprintln!(
            "USDZ ARKit strict: {}/{}",
            arkit.len(),
            required_arkit.len()
        );
    } else {
        assert!(arkit.is_empty());
        eprintln!(
            "USDZ ARKit strict: skipped {} packages (--arkit unavailable)",
            required_arkit.len()
        );
    }
    let failures: Vec<_> = results
        .iter()
        .filter(|(_, output)| !output.status.success())
        .map(|(case, output)| format!("{case}: {}", output_text(output)))
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    eprintln!("USD: {count}/{count} loads and strict, {packages} USDZ, 1 negative");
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
    let cohort = build_downstream_cohort();
    let mut cells = Vec::new();
    for source in cohort.sources {
        for layout in [GltfLayout::Glb, GltfLayout::Embedded, GltfLayout::Separate] {
            let case = format!("{}-{layout:?}", source.case_id);
            let (assets, report) = source.export_gltf(layout).unwrap();
            assert_export_losses(&report, &source.truth.expected_loss_codes);
            check_asset_names(&assets).unwrap_or_else(|error| panic!("{case}: {error}"));
            if layout == GltfLayout::Glb {
                check_glb_padding(&assets.primary)
                    .unwrap_or_else(|error| panic!("{case}: {error}"));
            }
            let expected = source.expected_gltf_sidecars(layout);
            let mut names: Vec<_> = assets
                .sidecars
                .iter()
                .map(|(name, _)| name.clone())
                .collect();
            names.sort_unstable();
            assert_eq!(names, expected, "{case}: exported sidecars");
            cells.push((source.case_id, case, assets, expected));
        }
    }
    let node = executable("BAOZI_NODE", "node");
    let module = validator_module();
    let (Some(node), Some(module)) = (node, module) else {
        unavailable(
            "BAOZI_REQUIRE_GLTF_VALIDATOR",
            "node and a gltf-validator module directory in BAOZI_GLTF_VALIDATOR are required",
        );
        return;
    };

    let scratch = Scratch::new();
    let count = cells.len();
    let mut version = None;
    for (source, case, assets, expected) in cells {
        let file = write_assets(&scratch.0.join(&case), &assets);
        let report = khronos_report(&scratch, &node, &module, &file);
        let issues = &report["issues"];
        check_khronos_issues(issues).unwrap_or_else(|error| panic!("{case}: {error}"));
        if matches!(source, "m4_strict_universal" | "m4_full_showcase") {
            let warnings: Vec<_> = issues["messages"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|issue| issue["severity"] == 1)
                .collect();
            assert!(
                warnings.len() <= 1
                    && warnings
                        .iter()
                        .all(|issue| issue["code"] == "NODE_SKINNED_MESH_NON_ROOT"),
                "{case}: unexpected validator warnings {warnings:?}"
            );
        }
        assert_eq!(report["external"], serde_json::json!(expected), "{case}");
        version = report["version"].as_str().map(str::to_owned);
    }
    eprintln!("gltf-validator {}: {count}/{count}", version.unwrap());
}

fn khronos_report(scratch: &Scratch, node: &Path, module: &Path, file: &Path) -> Value {
    let output = scratch.run(
        Command::new(node)
            .args(["-e", KHRONOS])
            .arg(module)
            .arg(file),
    );
    assert!(
        output.status.success(),
        "{}: {}",
        file.display(),
        output_text(&output)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn check_khronos_issues(issues: &Value) -> Result<(), String> {
    if issues["numErrors"] != 0
        || issues["messages"].as_array().unwrap().iter().any(|issue| {
            matches!(
                issue["code"].as_str(),
                Some("IO_ERROR" | "BUFFER_GLB_CHUNK_TOO_BIG")
            )
        })
    {
        return Err(format!("{issues:#}"));
    }
    Ok(())
}

fn check_glb_padding(bytes: &[u8]) -> Result<(), String> {
    let glb = gltf::binary::Glb::from_slice(bytes).map_err(|error| error.to_string())?;
    let document: Value = serde_json::from_slice(&glb.json).map_err(|error| error.to_string())?;
    let buffer = &document["buffers"][0];
    let declared = buffer["byteLength"]
        .as_u64()
        .and_then(|length| usize::try_from(length).ok())
        .ok_or("missing GLB buffer.byteLength")?;
    let binary = glb.bin.as_deref().ok_or("missing GLB BIN chunk")?;
    let padding = binary
        .get(declared..)
        .ok_or("GLB BIN chunk is shorter than buffer.byteLength")?;
    if padding.len() > 3 || padding.iter().any(|&byte| byte != 0) {
        return Err(format!(
            "invalid GLB BIN padding of {} bytes",
            padding.len()
        ));
    }
    Ok(())
}

#[test]
fn rejects_glb_with_more_than_three_zero_padding_bytes() {
    let (mut assets, _) = build_downstream_cohort().sources[0]
        .export_gltf(GltfLayout::Glb)
        .unwrap();
    check_glb_padding(&assets.primary).unwrap();
    let glb = &mut assets.primary;
    let json_length = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let bin_length = &mut glb[20 + json_length..24 + json_length];
    let padded = u32::from_le_bytes((*bin_length).try_into().unwrap()) + 4;
    bin_length.copy_from_slice(&padded.to_le_bytes());
    glb.extend([0; 4]);
    let length = glb.len() as u32;
    glb[8..12].copy_from_slice(&length.to_le_bytes());
    assert!(
        check_glb_padding(glb)
            .unwrap_err()
            .contains("invalid GLB BIN padding")
    );

    if let (Some(node), Some(module)) = (executable("BAOZI_NODE", "node"), validator_module()) {
        let scratch = Scratch::new();
        let file = write_assets(&scratch.0.join("padded"), &assets);
        let report = khronos_report(&scratch, &node, &module, &file);
        assert_eq!(report["issues"]["numErrors"], 0);
        assert!(
            check_khronos_issues(&report["issues"])
                .unwrap_err()
                .contains("BUFFER_GLB_CHUNK_TOO_BIG")
        );
    }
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
    check_asset_names(assets).unwrap_or_else(|error| panic!("{error}"));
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

fn check_asset_names(assets: &ExportedAssets) -> Result<(), String> {
    for name in
        std::iter::once(&assets.primary_name).chain(assets.sidecars.iter().map(|(name, _)| name))
    {
        if name.is_empty()
            || name.contains(['\\', ':'])
            || Path::new(name)
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err(format!("invalid exported asset name {name:?}"));
        }
    }
    Ok(())
}

#[test]
fn rejects_absolute_and_parent_components_before_writing_assets() {
    let scratch = Scratch::new();
    let dir = scratch.0.join("cell");
    for name in ["/absolute.bin", "nested/../escape.bin", "C:\\absolute.bin"] {
        for (primary, sidecar) in [(name, "texture.png"), ("asset.gltf", name)] {
            let assets = ExportedAssets::new(primary, vec![1], vec![(sidecar.into(), vec![2])]);
            let result = std::panic::catch_unwind(|| write_assets(&dir, &assets));
            assert!(result.is_err());
            assert!(
                !dir.exists(),
                "no assets may be written with invalid name {name}"
            );
        }
    }
}

fn validator_module() -> Option<PathBuf> {
    env::var_os("BAOZI_GLTF_VALIDATOR").map(|value| {
        let path = PathBuf::from(value);
        path.canonicalize()
            .ok()
            .filter(|path| path.join("package.json").is_file())
            .unwrap_or_else(|| {
                panic!(
                    "invalid BAOZI_GLTF_VALIDATOR module directory: {}",
                    path.display()
                )
            })
    })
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
        let configured = file(path);
        let executable = configured
            .canonicalize()
            .ok()
            .filter(|path| is_executable(path))
            .unwrap_or_else(|| panic!("invalid {variable} executable: {}", configured.display()));
        return Some(executable);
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
