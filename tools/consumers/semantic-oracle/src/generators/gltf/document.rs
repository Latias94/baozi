//! Writes the small glTF documents used by the generators, with one aligned buffer.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

pub(super) const BUFFER_URI: &str = "geometry.bin";
pub(super) const DATA_URI_PREFIX: &str = "data:application/octet-stream;base64,";
pub(super) const ARRAY_BUFFER: u32 = 34962;
pub(super) const ELEMENT_ARRAY_BUFFER: u32 = 34963;
pub(super) const U8: u32 = 5121;
pub(super) const U16: u32 = 5123;
pub(super) const U32: u32 = 5125;
pub(super) const F32: u32 = 5126;

#[derive(Clone, Copy, Debug)]
pub(super) enum Layout {
    Glb,
    Embedded,
    Separate,
}

impl Layout {
    pub(super) fn filename(self) -> &'static str {
        match self {
            Self::Glb => "structured.glb",
            Self::Embedded => "embedded.gltf",
            Self::Separate => "separate.gltf",
        }
    }
}

pub(super) struct Asset {
    pub(super) binary: Vec<u8>,
    document: Value,
}

impl Asset {
    pub(super) fn encode(&self, layout: Layout) -> Vec<u8> {
        let mut document = self.document.clone();
        match layout {
            Layout::Glb => glb(&serde_json::to_vec(&document).unwrap(), &self.binary),
            Layout::Embedded => {
                document["buffers"][0]["uri"] = json!(format!(
                    "{DATA_URI_PREFIX}{}",
                    STANDARD.encode(&self.binary)
                ));
                serde_json::to_vec(&document).unwrap()
            }
            Layout::Separate => {
                document["buffers"][0]["uri"] = json!(BUFFER_URI);
                serde_json::to_vec(&document).unwrap()
            }
        }
    }
}

#[derive(Default)]
pub(super) struct BufferBuilder {
    binary: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl BufferBuilder {
    pub(super) fn finish(self, mut document: Value) -> Asset {
        document["asset"] = json!({"version": "2.0"});
        document["buffers"] = json!([{"byteLength": self.binary.len()}]);
        document["bufferViews"] = Value::Array(self.views);
        document["accessors"] = Value::Array(self.accessors);
        Asset {
            binary: self.binary,
            document,
        }
    }

    pub(super) fn view(&mut self, bytes: impl IntoIterator<Item = u8>) -> usize {
        let offset = self.binary.len().next_multiple_of(4);
        self.binary.resize(offset, 0);
        self.binary.extend(bytes);
        let index = self.views.len();
        self.views.push(json!({
            "buffer": 0, "byteOffset": offset, "byteLength": self.binary.len() - offset,
        }));
        index
    }

    pub(super) fn accessor(&mut self, descriptor: Value) -> usize {
        let index = self.accessors.len();
        self.accessors.push(descriptor);
        index
    }

    pub(super) fn floats<const N: usize>(
        &mut self,
        rows: &[[f32; N]],
        kind: &str,
        target: Option<u32>,
    ) -> usize {
        let view = self.view(float_bytes(rows));
        if let Some(target) = target {
            self.views[view]["target"] = json!(target);
        }
        self.accessor(json!({
            "bufferView": view, "componentType": F32, "count": rows.len(), "type": kind,
        }))
    }

    pub(super) fn bounds<const N: usize>(&mut self, accessor: usize, rows: &[[f32; N]]) {
        let mut minimum = rows[0];
        let mut maximum = rows[0];
        for row in rows {
            for (axis, &value) in row.iter().enumerate() {
                minimum[axis] = minimum[axis].min(value);
                maximum[axis] = maximum[axis].max(value);
            }
        }
        self.accessors[accessor]["min"] = json!(minimum.as_slice());
        self.accessors[accessor]["max"] = json!(maximum.as_slice());
    }

    pub(super) fn indices(
        &mut self,
        bytes: impl IntoIterator<Item = u8>,
        component_type: u32,
        count: usize,
    ) -> usize {
        let view = self.view(bytes);
        self.views[view]["target"] = json!(ELEMENT_ARRAY_BUFFER);
        self.accessor(json!({
            "bufferView": view, "componentType": component_type, "count": count, "type": "SCALAR",
        }))
    }

    pub(super) fn joints(&mut self, rows: &[[u8; 4]]) -> usize {
        let view = self.view(rows.iter().flatten().copied());
        self.views[view]["target"] = json!(ARRAY_BUFFER);
        self.accessor(json!({
            "bufferView": view, "componentType": U8, "count": rows.len(), "type": "VEC4",
        }))
    }

    pub(super) fn interleaved_vertices(
        &mut self,
        vertices: &[Vertex],
        sparse: bool,
    ) -> VertexAccessors {
        const SPARSE_ROWS: [u8; 2] = [1, 3];

        let mut bytes = Vec::with_capacity(vertices.len() * 32);
        for (row, vertex) in vertices.iter().enumerate() {
            let position = if sparse && SPARSE_ROWS.contains(&(row as u8)) {
                [0.0; 3]
            } else {
                vertex.position
            };
            bytes.extend(position.into_iter().flat_map(f32::to_le_bytes));
            bytes.extend(vertex.uv0);
            bytes.extend([0; 2]);
            bytes.extend(vertex.uv1.into_iter().flat_map(u16::to_le_bytes));
            bytes.extend(vertex.color8);
            bytes.extend(vertex.color16.into_iter().flat_map(u16::to_le_bytes));
        }
        let view = self.view(bytes);
        self.views[view]["target"] = json!(ARRAY_BUFFER);
        self.views[view]["byteStride"] = json!(32);
        let count = vertices.len();
        let position = self.accessor(json!({
            "bufferView": view, "componentType": F32, "count": count, "type": "VEC3",
        }));
        let positions: Vec<_> = vertices.iter().map(|vertex| vertex.position).collect();
        self.bounds(position, &positions);
        if sparse {
            let values = SPARSE_ROWS.map(|row| positions[usize::from(row)]);
            let indices_view = self.view(SPARSE_ROWS);
            let values_view = self.view(float_bytes(&values));
            self.accessors[position]["sparse"] = json!({
                "count": SPARSE_ROWS.len(),
                "indices": {"bufferView": indices_view, "componentType": U8},
                "values": {"bufferView": values_view},
            });
        }
        let mut normalized = |offset, component_type, kind| {
            self.accessor(json!({
                "bufferView": view, "byteOffset": offset, "componentType": component_type,
                "count": count, "type": kind, "normalized": true,
            }))
        };
        VertexAccessors {
            position,
            uv: [normalized(12, U8, "VEC2"), normalized(16, U16, "VEC2")],
            color: [normalized(20, U8, "VEC4"), normalized(24, U16, "VEC4")],
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Vertex {
    pub(super) position: [f32; 3],
    pub(super) uv0: [u8; 2],
    pub(super) uv1: [u16; 2],
    pub(super) color8: [u8; 4],
    pub(super) color16: [u16; 4],
}

pub(super) struct VertexAccessors {
    position: usize,
    uv: [usize; 2],
    color: [usize; 2],
}

impl VertexAccessors {
    pub(super) fn attributes(&self, color16: bool) -> Value {
        json!({
            "POSITION": self.position, "TEXCOORD_0": self.uv[0], "TEXCOORD_1": self.uv[1],
            "COLOR_0": self.color[usize::from(color16)],
        })
    }
}

pub(super) fn translation_clip<const N: usize>(
    buffer: &mut BufferBuilder,
    name: &str,
    times: [f32; N],
    tracks: impl IntoIterator<Item = (usize, &'static str, [[f32; 3]; N])>,
) -> Value {
    let times = times.map(|time| [time]);
    let input = buffer.floats(&times, "SCALAR", None);
    buffer.bounds(input, &times);
    let mut samplers = Vec::new();
    let mut channels = Vec::new();
    for (node, interpolation, values) in tracks {
        channels.push(json!({
            "sampler": samplers.len(), "target": {"node": node, "path": "translation"},
        }));
        let output = buffer.floats(&values, "VEC3", None);
        samplers.push(json!({"input": input, "output": output, "interpolation": interpolation}));
    }
    json!({"name": name, "samplers": samplers, "channels": channels})
}

fn float_bytes<const N: usize>(rows: &[[f32; N]]) -> impl Iterator<Item = u8> + '_ {
    rows.iter().flatten().flat_map(|value| value.to_le_bytes())
}

fn glb(document: &[u8], binary: &[u8]) -> Vec<u8> {
    let json_len = document.len().next_multiple_of(4);
    let bin_len = binary.len().next_multiple_of(4);
    let len = 28 + json_len + bin_len;
    let mut bytes = Vec::with_capacity(len);
    bytes.extend(b"glTF\x02\0\0\0");
    bytes.extend(u32::try_from(len).unwrap().to_le_bytes());
    bytes.extend(u32::try_from(json_len).unwrap().to_le_bytes());
    bytes.extend(b"JSON");
    bytes.extend(document);
    bytes.resize(20 + json_len, b' ');
    bytes.extend(u32::try_from(bin_len).unwrap().to_le_bytes());
    bytes.extend(b"BIN\0");
    bytes.extend(binary);
    bytes.resize(len, 0);
    bytes
}
