#![forbid(unsafe_code)]

use std::{collections::BTreeMap, error::Error, path::PathBuf};

use baozi::scene::NodeId;
use baozi::{AssetPath, FsAssetIo, Importer};
use baozi_asset_consumer::prepare_for_render;
use baozi_render_wgpu::{
    AdapterSelector, Backend, CameraInput, RenderSettings, Renderer, adapter_report, adapters,
};
use serde_json::json;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let command = args
        .next()
        .ok_or("expected adapters or render; see README.md")?;
    let mut options = BTreeMap::new();
    let mut fallback = false;
    while let Some(key) = args.next() {
        if key == "--fallback" && command == "render" && !fallback {
            fallback = true;
            continue;
        }
        if !key.starts_with("--") {
            return Err(format!("unexpected argument {key}").into());
        }
        let value = args
            .next()
            .ok_or_else(|| format!("missing value for {key}"))?;
        if options.insert(key, value).is_some() {
            return Err("duplicate option".into());
        }
    }
    let explicit = options
        .remove("--backend")
        .map(|value| value.parse::<Backend>())
        .transpose()?;
    let backends = match &explicit {
        Some(backend) => std::slice::from_ref(backend),
        None => Backend::native(),
    };
    if command == "adapters" && options.is_empty() {
        let report = backends
            .iter()
            .copied()
            .flat_map(adapters)
            .map(|info| adapter_report(&info))
            .collect::<Vec<_>>();
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    if command != "render" {
        return Err(
            "expected adapters [--backend NAME] or render with asset and output options".into(),
        );
    }
    let selector = match (
        options.remove("--adapter"),
        options.remove("--vendor"),
        options.remove("--device"),
    ) {
        (Some(name), Some(vendor), Some(device)) => Some(AdapterSelector {
            name,
            vendor: parse_id(&vendor)?,
            device: parse_id(&device)?,
        }),
        (None, None, None) => None,
        _ => return Err("--adapter, --vendor, and --device must be supplied together".into()),
    };
    let asset = options.remove("--asset").ok_or("required option --asset")?;
    let output = PathBuf::from(
        options
            .remove("--output")
            .ok_or("required option --output")?,
    );
    let root = options.remove("--root");
    let width = options
        .remove("--width")
        .map(|v| v.parse())
        .transpose()?
        .unwrap_or(512);
    let height = options
        .remove("--height")
        .map(|v| v.parse())
        .transpose()?
        .unwrap_or(512);
    let clip = options
        .remove("--clip")
        .map(|v| v.parse::<usize>())
        .transpose()?;
    let time = options
        .remove("--time")
        .map(|v| v.parse::<f64>())
        .transpose()?
        .unwrap_or(0.0);
    let camera = match (options.remove("--camera-node"), options.remove("--eye")) {
        (Some(node), None) => CameraInput::Node(NodeId(node.parse()?)),
        (None, Some(eye)) => {
            let coordinates = eye
                .split(',')
                .map(str::parse::<f32>)
                .collect::<Result<Vec<_>, _>>()?;
            let eye: [f32; 3] = coordinates.try_into().map_err(|_| "--eye requires x,y,z")?;
            CameraInput::Eye(eye)
        }
        (None, None) => CameraInput::Fit,
        (Some(_), Some(_)) => return Err("choose either --camera-node or --eye".into()),
    };
    let source_revision = options.remove("--source-revision");
    if let Some(option) = options.keys().next() {
        return Err(format!("unknown option {option}; see README.md").into());
    }
    let rooted_scene = if let Some(root) = root {
        let path = AssetPath::new(&asset)?;
        let mut scene = Importer::default()
            .read_asset(&FsAssetIo::new(root), &path)?
            .scene;
        prepare_for_render(&mut scene)?;
        Some(scene)
    } else {
        None
    };
    let mut errors = Vec::new();
    let renderer = backends
        .iter()
        .find_map(
            |&backend| match Renderer::new(backend, selector.as_ref(), fallback) {
                Ok(renderer) => Some(renderer),
                Err(error) => {
                    errors.push(error.to_string());
                    None
                }
            },
        )
        .ok_or_else(|| errors.join("\n"))?;
    let settings = RenderSettings {
        width,
        height,
        camera,
    };
    let frame = match &rooted_scene {
        Some(scene) => renderer.render(scene, clip, time, settings)?,
        None => renderer.render_file(&asset, clip, time, settings)?,
    };
    let mut report = frame.report();
    report["source_revision"] = json!(source_revision);
    report["asset_path"] = json!(asset);
    report["clip"] = json!(clip);
    report["declared_time"] = json!(time);
    report["target"] = json!(std::env::consts::ARCH);
    report["os"] = json!(std::env::consts::OS);
    frame.save(&output, &report)?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

fn parse_id(value: &str) -> Result<u32, Box<dyn Error>> {
    Ok(if let Some(hex) = value.strip_prefix("0x") {
        u32::from_str_radix(hex, 16)?
    } else {
        value.parse()?
    })
}
