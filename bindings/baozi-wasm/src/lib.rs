#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! WebAssembly bridge for `@baozi3d/wasm`. Bulk outputs own their JavaScript buffers.

use std::rc::Rc;

mod error;
mod export;
#[cfg(feature = "model")]
mod model;
mod options;
mod progress;
mod report;
mod scene;
#[cfg(feature = "session")]
mod session;

#[cfg(feature = "model")]
pub use model::{check_recipe_bzi, format_source_bzi};
#[cfg(feature = "session")]
pub use session::WasmSession;

use baozi::eval::meshlets;
use baozi::eval::quality::analyze_scene_quality;
use baozi::scene::{Positions, TexcoordValues};
use baozi::{ImportLimits, ImportReport};
use js_sys::{Array, Float32Array, Float64Array, JsString, Uint8Array, Uint32Array};
use serde::{Serialize, de::DeserializeOwned};
use wasm_bindgen::prelude::*;

use self::error::{Failure, encode};
use self::options::{
    ExportOptions, FitMode, LoadOptions, MeshletOptions, NormalizeOptions, OptionObject,
    PipelineOptions,
};
use self::report::{
    Bounds, LoadInfo, MeshInfo, MeshQualityReport, PrimitiveInfo, SourceReport, Summary,
    diagnostics, scene_features,
};
use self::scene::{
    InputBytes, SceneState, allocation, bundle_path, check_input, copy_input, index, load,
    load_bundle,
};

// Snapshot immutable JS strings once. Array getters can change between reads, and
// wasm-bindgen would otherwise copy every UTF-8 payload before checking the budget.
fn checked_paths(
    paths: &Array,
    count: u32,
    mut remaining: u64,
    exceeded: impl Fn() -> Failure,
) -> Result<Vec<String>, Failure> {
    let mut checked = Vec::new();
    for index in 0..count {
        let value = paths.get(index);
        if !value.is_string() {
            return Err(Failure::options("expected string file paths"));
        }
        let path: JsString = value.unchecked_into();
        if u64::from(path.length()) > remaining {
            return Err(exceeded());
        }
        for scalar in char::decode_utf16(path.iter()) {
            let width = scalar.unwrap_or(char::REPLACEMENT_CHARACTER).len_utf8();
            remaining = remaining.checked_sub(width as u64).ok_or_else(&exceeded)?;
        }
        checked
            .try_reserve(1)
            .map_err(|_| allocation("paths", count as usize))?;
        checked.push(path);
    }
    Ok(checked.into_iter().map(String::from).collect())
}

/// Owns one validated Baozi scene and its browser resource limits.
#[wasm_bindgen]
pub struct WasmScene {
    state: SceneState,
    import_info: Rc<SourceReport>,
}

#[wasm_bindgen]
impl WasmScene {
    /// Imports a self-contained asset using a filename as the format hint.
    pub fn load(name: &str, data: Uint8Array, options: JsValue) -> Result<WasmScene, JsValue> {
        let options: LoadOptions = decode_options(options)?;
        let limits = ImportLimits::from(options.limits);
        let length = data.byte_len();
        check_input(length as u64, limits)?;
        let bytes = copy_input(&data, length)?;
        let progress = options.on_progress.clone();
        Ok(Self::from_report(
            progress.finish(load(name, bytes, options, limits))?,
            limits,
        ))
    }

    /// Checks and returns the canonical bundle path before the JavaScript facade reads its payload.
    #[wasm_bindgen(js_name = validateBundlePath)]
    pub fn validate_bundle_path(path: &str) -> Result<String, JsValue> {
        Ok(bundle_path(path)?.to_string())
    }

    /// Imports a primary asset and resolves relative dependencies from the supplied bundle.
    #[wasm_bindgen(js_name = loadBundle)]
    pub fn load_bundle(
        primary: &str,
        paths: Array,
        payloads: Array,
        options: JsValue,
    ) -> Result<WasmScene, JsValue> {
        let options: LoadOptions = decode_options(options)?;
        let limits = ImportLimits::from(options.limits);
        let count = paths.length();
        ImportLimits::check_count("files", count as usize, limits.max_files)
            .map_err(Failure::from)?;
        if count != payloads.length() {
            return Err(
                Failure::options("bundle paths and payloads must have the same length").into(),
            );
        }
        let path_limit = limits
            .max_asset_observation_bytes
            .min(limits.max_total_bytes);
        let paths = checked_paths(&paths, count, path_limit, || {
            Failure::new(
                "limitExceeded",
                "import.limit_exceeded",
                "bundle paths exceed the UTF-8 byte limit",
            )
        })?;
        let payloads = (0..count).map(|index| {
            payloads
                .get(index)
                .dyn_into::<Uint8Array>()
                .map_err(|_| Failure::options("bundle payloads must be Uint8Array views"))
        });
        let progress = options.on_progress.clone();
        let report = progress.finish(load_bundle(primary, paths, payloads, options, limits))?;
        Ok(Self::from_report(report, limits))
    }

    /// Returns the source format, diagnostics, and asset observations.
    #[wasm_bindgen(js_name = importInfo)]
    pub fn import_info(&self) -> Result<JsValue, JsValue> {
        encode(&LoadInfo::from(self.import_info.as_ref()))
    }

    /// Returns arena counts and animation metadata.
    pub fn summary(&self) -> Result<JsValue, JsValue> {
        encode(&Summary::from(&self.state.scene))
    }

    /// Measures surface topology, area, and signed volume across base-pose mesh placements.
    pub fn quality(&self) -> Result<JsValue, JsValue> {
        self.state.check_placement_work(true)?;
        let report = analyze_scene_quality(&self.state.scene).map_err(Failure::from)?;
        encode(&MeshQualityReport::from(report))
    }

    /// Returns the authored features present in the scene and the entities that own them.
    #[wasm_bindgen(js_name = inspectFeatures)]
    pub fn inspect_features(&self) -> Result<JsValue, JsValue> {
        encode(&scene_features(&self.state.scene))
    }

    /// Returns the name and primitive count of a logical mesh.
    #[wasm_bindgen(js_name = meshInfo)]
    pub fn mesh_info(&self, mesh: f64) -> Result<JsValue, JsValue> {
        encode(&MeshInfo::from(self.state.mesh(mesh)?))
    }

    /// Returns topology, counts, and attribute domains for a primitive.
    #[wasm_bindgen(js_name = primitiveInfo)]
    pub fn primitive_info(&self, mesh: f64, primitive: f64) -> Result<JsValue, JsValue> {
        encode(&PrimitiveInfo::from(self.state.primitive(mesh, primitive)?))
    }

    /// Copies packed XYZ positions at their authored precision into JavaScript memory.
    pub fn positions(&self, mesh: f64, primitive: f64) -> Result<JsValue, JsValue> {
        match &self.state.primitive(mesh, primitive)?.positions {
            Positions::F32(data) => Ok(Float32Array::from(data.as_flattened()).into()),
            Positions::F64(data) => Ok(Float64Array::from(data.as_flattened()).into()),
            _ => Err(
                Failure::new("internal", "scene.positions", "unsupported position layout").into(),
            ),
        }
    }

    /// Copies packed XYZ normals, returning null when the channel is absent.
    pub fn normals(&self, mesh: f64, primitive: f64) -> Result<JsValue, JsValue> {
        Ok(self
            .state
            .primitive(mesh, primitive)?
            .normals
            .as_ref()
            .map_or(JsValue::NULL, |channel| {
                Float32Array::from(channel.values.as_flattened()).into()
            }))
    }

    /// Copies packed XYZW tangents, returning null when the channel is absent.
    pub fn tangents(&self, mesh: f64, primitive: f64) -> Result<JsValue, JsValue> {
        Ok(self
            .state
            .primitive(mesh, primitive)?
            .tangents
            .as_ref()
            .map_or(JsValue::NULL, |channel| {
                Float32Array::from(channel.values.as_flattened()).into()
            }))
    }

    /// Copies one packed texture coordinate set, returning null when it is absent.
    pub fn texcoords(&self, mesh: f64, primitive: f64, set: f64) -> Result<JsValue, JsValue> {
        let primitive = self.state.primitive(mesh, primitive)?;
        let Some(channel) = primitive
            .texcoords
            .get(index("texture coordinate set", set)?)
        else {
            return Ok(JsValue::NULL);
        };
        let values = match &channel.values {
            TexcoordValues::Vec2(data) => data.as_flattened(),
            TexcoordValues::Vec3(data) => data.as_flattened(),
            _ => {
                return Err(Failure::new(
                    "internal",
                    "scene.texcoords",
                    "unsupported texture coordinate layout",
                )
                .into());
            }
        };
        Ok(Float32Array::from(values).into())
    }

    /// Copies explicit corner indices, returning null for an implicit stream.
    pub fn indices(&self, mesh: f64, primitive: f64) -> Result<JsValue, JsValue> {
        let rows = &self.state.primitive(mesh, primitive)?.indices;
        Ok(unsigned_rows(rows.as_deref()))
    }

    /// Copies polygon corner counts, returning null for other topologies.
    #[wasm_bindgen(js_name = polygonFaceSizes)]
    pub fn polygon_face_sizes(&self, mesh: f64, primitive: f64) -> Result<JsValue, JsValue> {
        let rows = &self.state.primitive(mesh, primitive)?.polygon_face_sizes;
        Ok(unsigned_rows(rows.as_deref()))
    }

    /// Returns the scene-space bounds of authored geometry in its base pose.
    #[wasm_bindgen(js_name = computeBounds)]
    pub fn compute_bounds(&self) -> Result<JsValue, JsValue> {
        self.state.check_placement_work(false)?;
        encode(&self.state.scene.compute_bounds().map(Bounds::from))
    }

    /// Validates the scene or throws a structured failure.
    pub fn validate(&self) -> Result<(), JsValue> {
        Ok(self.state.scene.validate().map_err(Failure::from)?)
    }

    /// Applies the selected conditioning passes atomically and returns diagnostics.
    pub fn condition(&mut self, options: JsValue) -> Result<JsValue, JsValue> {
        let options: PipelineOptions = decode_options(options)?;
        let Some(pipeline) = options.pipeline() else {
            return encode(&[] as &[report::Diagnostic<'_>]);
        };
        let rows = self.state.condition(pipeline)?;
        encode(&diagnostics(&rows))
    }

    /// Fits the scene in place and returns diagnostics.
    pub fn normalize(&mut self, options: JsValue) -> Result<JsValue, JsValue> {
        let options: NormalizeOptions = decode_options(options)?;
        let requires_fit = options.requires_fit();
        let bake_geometry = matches!(options.mode, FitMode::BakeGeometry);
        let pipeline = options.pipeline()?;
        if requires_fit {
            self.state.check_placement_work(bake_geometry)?;
        }
        let rows = self.state.condition(pipeline)?;
        encode(&diagnostics(&rows))
    }

    /// Returns an independently owned static scene sampled at a clip time in seconds.
    #[wasm_bindgen(js_name = bakeFrame)]
    pub fn bake_frame(&self, clip: f64, time_seconds: f64) -> Result<WasmScene, JsValue> {
        Ok(WasmScene {
            state: self.state.bake(clip, time_seconds)?,
            import_info: Rc::clone(&self.import_info),
        })
    }

    /// Partitions one primitive and returns four packed, JavaScript-owned meshlet streams.
    #[wasm_bindgen(js_name = buildMeshlets)]
    pub fn build_meshlets(
        &self,
        mesh: f64,
        primitive: f64,
        options: JsValue,
    ) -> Result<JsValue, JsValue> {
        let options: MeshletOptions = decode_options(options)?;
        let config = options.try_into()?;
        let source = self.state.primitive(mesh, primitive)?;
        let built = meshlets::build_meshlets(source, config).map_err(Failure::from)?;

        let ranges = collect_rows(built.meshlets.iter().map(|row| {
            [
                row.vertex_offset,
                row.vertex_count,
                row.triangle_offset,
                row.triangle_count,
            ]
        }))?;
        let bounds = collect_rows(built.bounds.iter().map(|row| {
            let [x, y, z] = row.center;
            let [ax, ay, az] = row.cone_apex;
            let [nx, ny, nz] = row.cone_axis;
            [x, y, z, row.radius, ax, ay, az, nx, ny, nz, row.cone_cutoff]
        }))?;

        encode(&MeshletStreams {
            vertices: Uint32Array::from(built.vertices.as_slice()),
            triangles: Uint8Array::from(built.triangles.as_flattened()),
            ranges: Uint32Array::from(ranges.as_flattened()),
            bounds: Float32Array::from(bounds.as_flattened()),
        })
    }

    /// Exports one asset selected by extension, returning owned bytes and diagnostics.
    #[wasm_bindgen(js_name = exportBytes)]
    pub fn export_bytes(&self, name: &str, options: JsValue) -> Result<JsValue, JsValue> {
        let options: ExportOptions = decode_options(options)?;
        let progress = options.on_progress.clone();
        let (bytes, report) = progress.finish(export::export(&self.state, name, options))?;
        encode(&ExportResult {
            bytes: Uint8Array::from(bytes.as_slice()),
            format: report.format.id,
            diagnostics: diagnostics(&report.diagnostics),
            loss_occurred: report.loss_occurred(),
            diagnostics_truncated: report.diagnostics_truncated(),
        })
    }
}

impl WasmScene {
    fn from_report(mut report: ImportReport, limits: ImportLimits) -> Self {
        let import_info = Rc::new(SourceReport::take(&mut report));
        let state = SceneState {
            scene: report.into_scene(),
            limits,
        };
        Self { state, import_info }
    }
}

impl InputBytes for Uint8Array {
    fn byte_len(&self) -> usize {
        self.length() as usize
    }

    fn copy_into(&self, output: &mut [u8]) -> Result<(), Failure> {
        if self.byte_len() != output.len() {
            return Err(Failure::options("the input buffer changed while importing"));
        }
        self.copy_to(output);
        Ok(())
    }
}

fn unsigned_rows(rows: Option<&[u32]>) -> JsValue {
    rows.map_or(JsValue::NULL, |rows| Uint32Array::from(rows).into())
}

fn decode_options<T: Default + DeserializeOwned>(value: JsValue) -> Result<T, JsValue> {
    if value.is_undefined() {
        Ok(T::default())
    } else {
        Ok(serde_wasm_bindgen::from_value::<OptionObject<T>>(value)
            .map_err(|error| Failure::options(error.to_string()))?
            .0)
    }
}

fn collect_rows<T>(rows: impl ExactSizeIterator<Item = T>) -> Result<Vec<T>, Failure> {
    let mut output = Vec::new();
    output
        .try_reserve_exact(rows.len())
        .map_err(|_| allocation("meshlet metadata", rows.len()))?;
    output.extend(rows);
    Ok(output)
}

#[derive(Serialize)]
struct MeshletStreams {
    #[serde(with = "serde_wasm_bindgen::preserve")]
    vertices: Uint32Array,
    #[serde(with = "serde_wasm_bindgen::preserve")]
    triangles: Uint8Array,
    #[serde(with = "serde_wasm_bindgen::preserve")]
    ranges: Uint32Array,
    #[serde(with = "serde_wasm_bindgen::preserve")]
    bounds: Float32Array,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportResult<'a> {
    #[serde(with = "serde_wasm_bindgen::preserve")]
    bytes: Uint8Array,
    format: &'static str,
    diagnostics: Vec<report::Diagnostic<'a>>,
    loss_occurred: bool,
    diagnostics_truncated: bool,
}
