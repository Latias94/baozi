use js_sys::{Array, Float32Array, Function, Uint8Array};
use wasm_bindgen::prelude::*;

use crate::engine::pipeline::{ExportConfig, PipelineConfig};
use crate::engine::{LoadConfig, WorkbenchSession, supported_formats_json};

#[wasm_bindgen]
pub struct WasmWorkbench {
    session: WorkbenchSession,
    last_preview_glb: Vec<u8>,
    last_export_bytes: Vec<u8>,
    last_meshlet_positions: Vec<f32>,
    last_meshlet_normals: Vec<f32>,
    last_meshlet_colors: Vec<f32>,
}

impl Default for WasmWorkbench {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl WasmWorkbench {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self {
            session: WorkbenchSession::new(),
            last_preview_glb: Vec::new(),
            last_export_bytes: Vec::new(),
            last_meshlet_positions: Vec::new(),
            last_meshlet_normals: Vec::new(),
            last_meshlet_colors: Vec::new(),
        }
    }

    pub fn supported_formats(&self) -> String {
        supported_formats_json()
    }

    pub fn load_bundle(
        &mut self,
        names: Array,
        buffers: Array,
        primary_hint: Option<String>,
        config_json: &str,
        progress_cb: Option<Function>,
    ) -> Result<String, JsValue> {
        let config: LoadConfig =
            serde_json::from_str(config_json).map_err(|e| JsValue::from_str(&e.to_string()))?;
        let files = collect_files(names, buffers)?;
        let outcome = self
            .session
            .load_files(files, primary_hint, &config, |stage, fraction| {
                if let Some(cb) = &progress_cb {
                    let frac = fraction
                        .map(|f| JsValue::from_f64(f64::from(f)))
                        .unwrap_or(JsValue::NULL);
                    let _ = cb.call2(&JsValue::NULL, &JsValue::from_str(stage), &frac);
                }
            })
            .map_err(|err| JsValue::from_str(&err))?;
        self.last_preview_glb = outcome.preview_glb;
        serde_json::to_string(&outcome.summary).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    pub fn apply_pipeline(&mut self, config_json: &str) -> Result<String, JsValue> {
        let config: PipelineConfig =
            serde_json::from_str(config_json).map_err(|e| JsValue::from_str(&e.to_string()))?;
        let outcome = self
            .session
            .apply_pipeline(&config)
            .map_err(|err| JsValue::from_str(&err))?;
        self.last_preview_glb = outcome.preview_glb;
        let payload = serde_json::json!({
            "inspection": outcome.inspection,
            "summary": outcome.summary,
            "preview_glb_bytes": self.last_preview_glb.len(),
        });
        serde_json::to_string(&payload).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    pub fn compute_quality_and_hash(&self) -> Result<String, JsValue> {
        let metrics = self
            .session
            .compute_quality_and_hash()
            .map_err(|err| JsValue::from_str(&err))?;
        serde_json::to_string(&metrics).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    pub fn build_meshlets(
        &mut self,
        max_vertices: usize,
        max_triangles: usize,
        cone_weight: f32,
        visibility_json: &str,
    ) -> Result<String, JsValue> {
        let visibility: Vec<(usize, bool)> = serde_json::from_str(visibility_json)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        let built = self
            .session
            .build_meshlets(max_vertices, max_triangles, cone_weight, &visibility)
            .map_err(|err| JsValue::from_str(&err))?;
        self.last_meshlet_positions = built.positions;
        self.last_meshlet_normals = built.normals;
        self.last_meshlet_colors = built.colors;
        serde_json::to_string(&built.stats).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    pub fn export_scene(&mut self, pipe_json: &str, export_json: &str) -> Result<String, JsValue> {
        let pipe: PipelineConfig =
            serde_json::from_str(pipe_json).map_err(|e| JsValue::from_str(&e.to_string()))?;
        let export: ExportConfig =
            serde_json::from_str(export_json).map_err(|e| JsValue::from_str(&e.to_string()))?;
        let output = self
            .session
            .export(&pipe, &export)
            .map_err(|err| JsValue::from_str(&err))?;
        self.last_export_bytes = output.bytes;
        serde_json::to_string(&output.meta).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    pub fn diff_bundle(
        &self,
        names: Array,
        buffers: Array,
        primary_hint: Option<String>,
        config_json: &str,
    ) -> Result<String, JsValue> {
        let config: LoadConfig =
            serde_json::from_str(config_json).map_err(|e| JsValue::from_str(&e.to_string()))?;
        let files = collect_files(names, buffers)?;
        let diff = self
            .session
            .diff_with_files(files, primary_hint, &config)
            .map_err(|err| JsValue::from_str(&err))?;
        serde_json::to_string(&diff).map_err(|e| JsValue::from_str(&e.to_string()))
    }

    pub fn take_preview_glb(&mut self) -> Uint8Array {
        let bytes = std::mem::take(&mut self.last_preview_glb);
        Uint8Array::from(bytes.as_slice())
    }

    pub fn take_export_bytes(&mut self) -> Uint8Array {
        let bytes = std::mem::take(&mut self.last_export_bytes);
        Uint8Array::from(bytes.as_slice())
    }

    pub fn take_meshlet_positions(&mut self) -> Float32Array {
        let data = std::mem::take(&mut self.last_meshlet_positions);
        Float32Array::from(data.as_slice())
    }

    pub fn take_meshlet_normals(&mut self) -> Float32Array {
        let data = std::mem::take(&mut self.last_meshlet_normals);
        Float32Array::from(data.as_slice())
    }

    pub fn take_meshlet_colors(&mut self) -> Float32Array {
        let data = std::mem::take(&mut self.last_meshlet_colors);
        Float32Array::from(data.as_slice())
    }
}

fn collect_files(names: Array, buffers: Array) -> Result<Vec<(String, Vec<u8>)>, JsValue> {
    if names.length() != buffers.length() {
        return Err(JsValue::from_str("names and buffers length mismatch"));
    }
    let mut files = Vec::with_capacity(names.length() as usize);
    for i in 0..names.length() {
        let name = names
            .get(i)
            .as_string()
            .ok_or_else(|| JsValue::from_str("file name must be a string"))?;
        let array = Uint8Array::new(&buffers.get(i));
        files.push((name, array.to_vec()));
    }
    Ok(files)
}
