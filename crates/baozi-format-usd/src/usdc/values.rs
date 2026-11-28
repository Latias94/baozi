//! Typed Crate 0.8.0 values. Type IDs follow Pixar v25.11 `sdf/crateDataTypes.h`.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use baozi_import::{
    DecodeBudget, ImportContext, ImportError, ImportLimits, try_reserve_map, try_reserve_set,
};

use crate::layer::{Field, ListOp, Name, Reference, Value, push};

use super::compression::integers;
use super::structure::Tables;
use super::{Reader, Scratch, checkpoint, hash_bytes, invalid, owned_name, size};

const STRING: u8 = 10;
const ASSET: u8 = 12;
const DICTIONARY: u8 = 31;
const TOKEN_LIST: u8 = 32;
const STRING_LIST: u8 = 33;
const PATH_LIST: u8 = 34;
const REFERENCE_LIST: u8 = 35;
const PATH_VECTOR: u8 = 40;
const TOKEN_VECTOR: u8 = 41;
const PERMISSION: u8 = 43;
const VARIANT_SELECTION: u8 = 45;
const PAYLOAD: u8 = 47;
const DOUBLE_VECTOR: u8 = 48;
const LAYER_OFFSETS: u8 = 49;
const STRING_VECTOR: u8 = 50;
const VALUE_BLOCK: u8 = 51;
const NESTED_VALUE: u8 = 52;
const UNREGISTERED_VALUE: u8 = 53;
const PAYLOAD_LIST: u8 = 55;

const ARRAY: u64 = 1 << 63;
const INLINE: u64 = 1 << 62;
const COMPRESSED: u64 = 1 << 61;
const RESERVED: u64 = 0x1f << 56;
const PAYLOAD_MASK: u64 = (1 << 48) - 1;
const BOOT: u64 = 88;
const MIN_COMPRESSED_ARRAY: usize = 16;
const MAX_VALUE_DEPTH: usize = 128;

#[derive(Clone, Copy)]
pub(super) struct Rep(u64);

impl Rep {
    pub(super) const TOKEN: u8 = 11;
    pub(super) const SPECIFIER: u8 = 42;
    pub(super) const VARIABILITY: u8 = 44;
    pub(super) const TIME_SAMPLES: u8 = 46;

    pub(super) fn read(reader: &mut Reader<'_>, end: usize) -> Result<Self, ImportError> {
        let rep = Self(reader.u64()?);
        let kind = rep.kind();
        if !(1..=55).contains(&kind) || rep.0 & RESERVED != 0 {
            return Err(invalid("invalid USDC 0.8.0 value type or flags"));
        }
        if rep.is_array() {
            if rep.is_inline() || kind > 30 || (rep.is_compressed() && !(3..=9).contains(&kind)) {
                return Err(invalid("invalid USDC array flags"));
            }
            if rep.payload() == 0 && !rep.is_compressed() {
                return Ok(rep);
            }
        } else {
            if rep.is_compressed() {
                return Err(invalid("USDC scalar has an array compression flag"));
            }
            if rep.is_inline() {
                if matches!(kind, 1..=15 | 19..=31 | 42..=44 | VALUE_BLOCK)
                    && rep.payload() <= u64::from(u32::MAX)
                {
                    return Ok(rep);
                }
                return Err(invalid("invalid USDC inline value representation"));
            }
            if matches!(kind, 1..=4 | 7..=8 | STRING | Self::TOKEN | ASSET | Self::SPECIFIER | PERMISSION | Self::VARIABILITY | VALUE_BLOCK)
            {
                return Err(invalid("USDC value is missing its required inline flag"));
            }
        }
        let minimum = if rep.is_array() { 8 } else { 1 };
        let offset = rep.payload();
        if offset < BOOT || offset + minimum > end as u64 {
            return Err(invalid("USDC value offset is outside the value area"));
        }
        Ok(rep)
    }

    pub(super) fn kind(self) -> u8 {
        (self.0 >> 48) as u8
    }

    pub(super) fn inline_as(self, kind: u8) -> Result<u32, ImportError> {
        if !self.is_inline() || self.kind() != kind {
            return Err(invalid("unexpected type for USDC field"));
        }
        Ok(self.payload() as u32)
    }

    fn payload(self) -> u64 {
        self.0 & PAYLOAD_MASK
    }

    fn is_array(self) -> bool {
        self.0 & ARRAY != 0
    }

    fn is_inline(self) -> bool {
        self.0 & INLINE != 0
    }

    fn is_compressed(self) -> bool {
        self.0 & COMPRESSED != 0
    }
}

pub(super) struct Values<'t, 'a, 'io> {
    tables: &'t Tables<'a>,
    end: usize,
    pub(super) budget: &'t DecodeBudget,
    pub(super) ctx: &'t ImportContext<'io>,
}

impl<'t, 'a, 'io> Values<'t, 'a, 'io> {
    pub(super) fn new(
        tables: &'t Tables<'a>,
        end: usize,
        budget: &'t DecodeBudget,
        ctx: &'t ImportContext<'io>,
    ) -> Self {
        Self {
            tables,
            end,
            budget,
            ctx,
        }
    }

    pub(super) fn field(
        &self,
        key: &str,
        rep: Rep,
        fields: &mut Vec<Field<'a>>,
    ) -> Result<(), ImportError> {
        require_field_type(key, rep)?;
        let key = match key {
            "variantSelection" => "variants",
            "variantSetNames" => "variantSets",
            "inheritPaths" => "inherits",
            _ => key,
        };
        if list_type(rep.kind()) {
            let mut reader = self.tables.value_reader(rep.payload())?;
            let mut header = ListHeader::read(&mut reader)?;
            if header.empty() {
                return push(
                    fields,
                    Field {
                        name: owned_name(key, "", self.ctx)?,
                        value: Value::Array(Vec::new()),
                        operation: None,
                    },
                    self.budget,
                );
            }
            for (bit, operation) in LIST_OPERATIONS {
                if header.take(bit) {
                    let value = self.list_items(&mut reader, rep.kind())?;
                    push(
                        fields,
                        Field {
                            name: owned_name(key, "", self.ctx)?,
                            value,
                            operation,
                        },
                        self.budget,
                    )?;
                }
            }
            return Ok(());
        }
        let value = self.decode(rep, 0)?;
        push(
            fields,
            Field {
                name: owned_name(key, "", self.ctx)?,
                value,
                operation: None,
            },
            self.budget,
        )
    }

    pub(super) fn path_list(&self, rep: Rep) -> Result<(Value<'a>, Option<ListOp>), ImportError> {
        if rep.kind() != PATH_LIST || rep.is_array() {
            return Err(invalid(
                "USDC relationship or connection is missing a path list",
            ));
        }
        let mut reader = self.tables.value_reader(rep.payload())?;
        let mut header = ListHeader::read(&mut reader)?;
        if header.0.count_ones() > 1 {
            return Ok((self.combined_paths(&mut reader, header)?, None));
        }
        for (bit, operation) in LIST_OPERATIONS {
            if header.take(bit) {
                return Ok((self.list_items(&mut reader, PATH_LIST)?, operation));
            }
        }
        Ok((Value::Array(Vec::new()), None))
    }

    fn combined_paths(
        &self,
        reader: &mut Reader<'a>,
        mut header: ListHeader,
    ) -> Result<Value<'a>, ImportError> {
        let mut groups = [&[][..]; LIST_OPERATIONS.len()];
        for (i, (bit, _)) in LIST_OPERATIONS.into_iter().enumerate() {
            if !header.take(bit) {
                continue;
            }
            let count = reader.count()?;
            let (ids, _) = reader.take(size(count, 4)?)?.as_chunks::<4>();
            for (row, &id) in ids.iter().enumerate() {
                checkpoint(self.ctx, row)?;
                self.tables.require_path(u32::from_le_bytes(id))?;
            }
            groups[i] = ids;
        }

        // SdfListOp applies Delete, Add, Prepend, Append, then Reorder. A single authored
        // spec has an empty weaker list. Appended items move to the end even if already present.
        let [_, added, prepended, appended, _, ordered] = groups;
        let source = prepended.iter().chain(added).chain(appended);
        let front = prepended.len() + added.len();
        let count = front + appended.len();
        let capacity = count.max(ordered.len());
        let _map = self.ctx.reserve_bytes(
            "USDC property path order",
            hash_bytes::<(u32, usize)>(capacity)?,
        )?;
        let mut positions = HashMap::new();
        try_reserve_map(&mut positions, capacity, "USDC property path order")?;
        for (i, &id) in source.clone().enumerate() {
            checkpoint(self.ctx, i)?;
            let id = u32::from_le_bytes(id);
            if i < front {
                positions.entry(id).or_insert(i);
            } else {
                positions.insert(id, i);
            }
        }
        let mut paths = Scratch::new(
            positions.len(),
            "USDC effective property path indices",
            self.ctx,
        )?;
        for (i, &id) in source.enumerate() {
            checkpoint(self.ctx, i)?;
            let id = u32::from_le_bytes(id);
            if positions.get(&id) == Some(&i) {
                paths.rows.push(id);
            }
        }
        let mut output = self.budget.array(paths.rows.len(), "USDC property paths")?;
        if ordered.is_empty() {
            self.extend_paths(&paths.rows, &mut output)?;
        } else {
            self.reorder_paths(&paths.rows, ordered, &mut positions, &mut output)?;
        }
        Ok(Value::Array(output))
    }

    fn reorder_paths(
        &self,
        paths: &[u32],
        ordered: &[[u8; 4]],
        positions: &mut HashMap<u32, usize>,
        output: &mut Vec<Value<'a>>,
    ) -> Result<(), ImportError> {
        positions.clear();
        for (i, &id) in ordered.iter().enumerate() {
            checkpoint(self.ctx, i)?;
            positions.entry(u32::from_le_bytes(id)).or_insert(i);
        }
        // Each ordered path moves together with the following unlisted paths. The prefix
        // before the first ordered path keeps its original position.
        let mut runs = Scratch::filled(
            ordered.len(),
            None::<(usize, usize)>,
            "USDC property path order runs",
            self.ctx,
        )?;
        let mut previous = None;
        let mut start = 0;
        for (i, id) in paths.iter().enumerate() {
            checkpoint(self.ctx, i)?;
            if let Some(&next) = positions.get(id) {
                if let Some(row) = previous {
                    runs.rows[row] = Some((start, i));
                } else {
                    self.extend_paths(&paths[..i], output)?;
                }
                previous = Some(next);
                start = i;
            }
        }
        let Some(row) = previous else {
            return self.extend_paths(paths, output);
        };
        runs.rows[row] = Some((start, paths.len()));
        for (i, run) in runs.rows.into_iter().enumerate() {
            checkpoint(self.ctx, i)?;
            if let Some((start, end)) = run {
                self.extend_paths(&paths[start..end], output)?;
            }
        }
        Ok(())
    }

    fn extend_paths(&self, paths: &[u32], output: &mut Vec<Value<'a>>) -> Result<(), ImportError> {
        for (i, &id) in paths.iter().enumerate() {
            checkpoint(self.ctx, i)?;
            output.push(Value::Path(self.tables.path(id, self.ctx)?));
        }
        Ok(())
    }

    pub(super) fn token_vector(
        &self,
        rep: Rep,
        mut visit: impl FnMut(u32) -> Result<(), ImportError>,
    ) -> Result<(), ImportError> {
        if rep.kind() != TOKEN_VECTOR {
            return Err(invalid("USDC structural child list is not a token vector"));
        }
        let mut reader = self.tables.value_reader(rep.payload())?;
        let count = reader.count()?;
        let mut reader = Reader::new(reader.take(size(count, 4)?)?);
        for i in 0..count {
            checkpoint(self.ctx, i)?;
            let token = reader.u32()?;
            if self.tables.token(token)?.is_empty() {
                return Err(invalid("empty name in USDC structural child list"));
            }
            visit(token)?;
        }
        Ok(())
    }

    pub(super) fn sublayers(
        &self,
        paths: Rep,
        offsets: Option<Rep>,
    ) -> Result<Value<'a>, ImportError> {
        if paths.kind() != STRING_VECTOR || offsets.is_some_and(|rep| rep.kind() != LAYER_OFFSETS) {
            return Err(invalid("invalid USDC sublayer field representation"));
        }
        let mut paths = self.tables.value_reader(paths.payload())?;
        let count = paths.count()?;
        let mut paths = Reader::new(paths.take(size(count, 4)?)?);
        let offsets = offsets
            .map(|rep| self.tables.value_reader(rep.payload()))
            .transpose()?;
        let mut offsets = if let Some(mut offsets) = offsets {
            if offsets.count()? != count {
                return Err(invalid("USDC sublayer and layer offset counts differ"));
            }
            Some(Reader::new(offsets.take(size(count, 16)?)?))
        } else {
            None
        };
        let mut arcs = self.budget.array(count, "USDC sublayers")?;
        for i in 0..count {
            checkpoint(self.ctx, i)?;
            let asset = self.name(STRING, paths.u32()?)?;
            if asset.is_empty() {
                return Err(invalid("empty USDC sublayer path"));
            }
            let (offset, scale) = offsets
                .as_mut()
                .map(layer_offset)
                .transpose()?
                .unwrap_or((0., 1.));
            arcs.push(Value::Reference(Reference {
                asset: Some(asset),
                target: None,
                offset,
                scale,
            }));
        }
        Ok(Value::Array(arcs))
    }

    pub(super) fn attribute(&self, rep: Rep, declared: &str) -> Result<Value<'a>, ImportError> {
        attribute_rep(rep, declared)?;
        self.decode(rep, 0)
    }

    pub(super) fn decode(&self, rep: Rep, depth: usize) -> Result<Value<'a>, ImportError> {
        self.ctx.check_cancelled()?;
        ImportLimits::check_count(
            "USDC value nesting",
            depth,
            self.ctx.limits().max_depth.min(MAX_VALUE_DEPTH),
        )?;
        let kind = rep.kind();
        let shape = Shape::for_kind(kind);
        if rep.is_array() {
            return self.array(rep, shape);
        }
        if rep.is_inline() {
            if let Some(shape) = shape {
                return self.inline(shape, rep.payload() as u32);
            }
            return self.inline_other(rep);
        }
        let mut reader = self.tables.value_reader(rep.payload())?;
        if let Some(shape) = shape {
            return self.element(shape, &mut reader);
        }
        match kind {
            DICTIONARY => self.dictionary(&mut reader, depth),
            PATH_VECTOR => self.indexed_array(&mut reader, names::PATH),
            TOKEN_VECTOR => self.indexed_array(&mut reader, Self::TOKEN),
            STRING_VECTOR => self.indexed_array(&mut reader, STRING),
            VARIANT_SELECTION => self.variant_selections(&mut reader),
            DOUBLE_VECTOR => self.raw_array(&mut reader, Shape::Scalar(Number::Double)),
            LAYER_OFFSETS => self.raw_array(&mut reader, Shape::Vector(Number::Double, 2)),
            PAYLOAD => self.reference(&mut reader, false),
            NESTED_VALUE | UNREGISTERED_VALUE => self.nested(&mut reader, depth + 1),
            _ => Err(ImportError::invalid_data(format!(
                "unsupported USDC value type {kind}"
            ))),
        }
    }

    fn inline_other(&self, rep: Rep) -> Result<Value<'a>, ImportError> {
        let bits = rep.payload() as u32;
        match rep.kind() {
            STRING | Self::TOKEN => Ok(Value::Text(self.name(rep.kind(), bits)?)),
            ASSET => Ok(Value::Asset(self.token_owned(bits)?)),
            DICTIONARY if bits == 0 => Ok(Value::Dictionary(Vec::new())),
            VALUE_BLOCK if bits == 0 => Ok(Value::None),
            PERMISSION => match bits {
                0 => Ok(Value::Text(Cow::Borrowed("public"))),
                1 => Ok(Value::Text(Cow::Borrowed("private"))),
                _ => Err(invalid("invalid USDC permission")),
            },
            _ => Err(invalid("invalid USDC inline field value")),
        }
    }

    fn inline(&self, shape: Shape, bits: u32) -> Result<Value<'a>, ImportError> {
        let bytes = bits.to_le_bytes();
        let mut reader = Reader::new(&bytes);
        match shape {
            Shape::Scalar(Number::Long) => Ok(Value::Integer(i64::from(bits as i32))),
            Shape::Scalar(Number::ULong) => Ok(Value::Integer(i64::from(bits))),
            Shape::Scalar(Number::Double) => Ok(Value::Float(f64::from(f32::from_bits(bits)))),
            Shape::Scalar(number) if number.width() >= 4 || bits < 1 << (number.width() * 8) => {
                number.read(&mut reader)
            }
            Shape::Scalar(_) => Err(invalid("invalid padding in USDC inline scalar")),
            Shape::Vector(Number::Half, 2) => self.element(shape, &mut reader),
            Shape::Vector(number, lanes) => {
                let mut tuple = self.budget.array(lanes, "USDC vector lanes")?;
                for &lane in &bytes[..lanes] {
                    tuple.push(number.widen_integer(i32::from(lane as i8)));
                }
                Ok(Value::Tuple(tuple))
            }
            Shape::Matrix(edge) => self.matrix(edge, |row, col| {
                Ok(Value::Float(if row == col {
                    f64::from(bytes[row] as i8)
                } else {
                    0.0
                }))
            }),
            Shape::Quaternion(_) => Err(invalid("USDC quaternion cannot be inline")),
        }
    }

    fn element(&self, shape: Shape, reader: &mut Reader<'_>) -> Result<Value<'a>, ImportError> {
        match shape {
            Shape::Scalar(number) => number.read(reader),
            Shape::Vector(number, lanes) => {
                let mut tuple = self.budget.array(lanes, "USDC vector lanes")?;
                for _ in 0..lanes {
                    tuple.push(number.read(reader)?);
                }
                Ok(Value::Tuple(tuple))
            }
            Shape::Quaternion(number) => {
                // Gf stores imaginary xyz followed by real. USDA writes the real lane first.
                let [x, y, z, w] = [
                    number.read(reader)?,
                    number.read(reader)?,
                    number.read(reader)?,
                    number.read(reader)?,
                ];
                let mut tuple = self.budget.array(4, "USDC quaternion lanes")?;
                tuple.extend([w, x, y, z]);
                Ok(Value::Tuple(tuple))
            }
            Shape::Matrix(edge) => self.matrix(edge, |_, _| Number::Double.read(reader)),
        }
    }

    fn matrix(
        &self,
        edge: usize,
        mut lane: impl FnMut(usize, usize) -> Result<Value<'a>, ImportError>,
    ) -> Result<Value<'a>, ImportError> {
        let mut matrix = self.budget.array(edge, "USDC matrix rows")?;
        for row in 0..edge {
            let mut columns = self.budget.array(edge, "USDC matrix lanes")?;
            for col in 0..edge {
                columns.push(lane(row, col)?);
            }
            matrix.push(Value::Tuple(columns));
        }
        Ok(Value::Tuple(matrix))
    }

    fn array(&self, rep: Rep, shape: Option<Shape>) -> Result<Value<'a>, ImportError> {
        if rep.payload() == 0 {
            return Ok(Value::Array(Vec::new()));
        }
        let mut reader = self.tables.value_reader(rep.payload())?;
        if let Some(shape) = shape {
            if rep.is_compressed() {
                let count = reader.count()?;
                if count >= MIN_COMPRESSED_ARRAY {
                    return self.compressed_array(&mut reader, shape, count);
                }
                return self.raw_elements(&mut reader, shape, count);
            }
            return self.raw_array(&mut reader, shape);
        }
        self.indexed_array(&mut reader, rep.kind())
    }

    fn raw_array(&self, reader: &mut Reader<'_>, shape: Shape) -> Result<Value<'a>, ImportError> {
        let count = reader.count()?;
        self.raw_elements(reader, shape, count)
    }

    fn raw_elements(
        &self,
        reader: &mut Reader<'_>,
        shape: Shape,
        count: usize,
    ) -> Result<Value<'a>, ImportError> {
        let mut rows = Reader::new(reader.take(size(count, shape.width())?)?);
        let mut output = self.budget.array(count, "USDC array values")?;
        for i in 0..count {
            checkpoint(self.ctx, i)?;
            output.push(self.element(shape, &mut rows)?);
        }
        Ok(Value::Array(output))
    }

    fn compressed_array(
        &self,
        reader: &mut Reader<'_>,
        shape: Shape,
        count: usize,
    ) -> Result<Value<'a>, ImportError> {
        let Shape::Scalar(number) = shape else {
            return Err(invalid("USDC compound array cannot be compressed"));
        };
        match number {
            Number::Int | Number::UInt => {
                let rows = integers::<u32>(reader, count, self.ctx)?;
                self.map_array(&rows.rows, |&n| {
                    Ok(Value::Integer(if number == Number::Int {
                        i64::from(n as i32)
                    } else {
                        i64::from(n)
                    }))
                })
            }
            Number::Long | Number::ULong => {
                let rows = integers::<u64>(reader, count, self.ctx)?;
                self.map_array(&rows.rows, |&n| {
                    if number == Number::Long {
                        Ok(Value::Integer(n as i64))
                    } else {
                        unsigned(n)
                    }
                })
            }
            Number::Half | Number::Float | Number::Double => match reader.u8()? {
                b'i' => {
                    let rows = integers::<u32>(reader, count, self.ctx)?;
                    self.map_array(&rows.rows, |&n| Ok(number.widen_integer(n as i32)))
                }
                b't' => {
                    let palette_count = reader.u32()? as usize;
                    let palette = reader.take(size(palette_count, number.width())?)?;
                    let rows = integers::<u32>(reader, count, self.ctx)?;
                    self.map_array(&rows.rows, |&n| {
                        if n as usize >= palette_count {
                            return Err(invalid("USDC float palette index out of bounds"));
                        }
                        number.read(&mut Reader::new(&palette[n as usize * number.width()..]))
                    })
                }
                _ => Err(invalid("invalid USDC float compression code")),
            },
            _ => Err(invalid("unsupported USDC compressed array type")),
        }
    }

    fn map_array<T>(
        &self,
        rows: &[T],
        mut map: impl FnMut(&T) -> Result<Value<'a>, ImportError>,
    ) -> Result<Value<'a>, ImportError> {
        let mut output = self.budget.array(rows.len(), "USDC array values")?;
        for (i, row) in rows.iter().enumerate() {
            checkpoint(self.ctx, i)?;
            output.push(map(row)?);
        }
        Ok(Value::Array(output))
    }

    fn indexed_array(&self, reader: &mut Reader<'_>, kind: u8) -> Result<Value<'a>, ImportError> {
        let count = reader.count()?;
        let mut rows = Reader::new(reader.take(size(count, 4)?)?);
        let mut output = self.budget.array(count, "USDC indexed values")?;
        for i in 0..count {
            checkpoint(self.ctx, i)?;
            let index = rows.u32()?;
            output.push(match kind {
                names::PATH => {
                    let path = self.tables.path(index, self.ctx)?;
                    if path.is_empty() {
                        return Err(invalid("empty path in USDC path vector or list"));
                    }
                    Value::Path(path)
                }
                ASSET => Value::Asset(self.name(STRING, index)?),
                STRING | Self::TOKEN => Value::Text(self.name(kind, index)?),
                _ => return Err(invalid("invalid USDC indexed array type")),
            });
        }
        Ok(Value::Array(output))
    }

    fn token_owned(&self, token: u32) -> Result<Name<'a>, ImportError> {
        owned_name(self.tables.token(token)?, "", self.ctx)
    }

    fn name(&self, kind: u8, index: u32) -> Result<Name<'a>, ImportError> {
        match kind {
            Self::TOKEN => self.token_owned(index),
            _ => owned_name(self.tables.string(index)?, "", self.ctx),
        }
    }

    fn dictionary(&self, reader: &mut Reader<'_>, depth: usize) -> Result<Value<'a>, ImportError> {
        let count = reader.count()?;
        if size(count, 20)? > reader.remaining() {
            return Err(invalid("USDC dictionary exceeds remaining value area"));
        }
        let mut entries = self.budget.array(count, "USDC dictionary entries")?;
        let mut keys = HashSet::new();
        let _keys = self
            .ctx
            .reserve_bytes("USDC dictionary keys", hash_bytes::<&str>(count)?)?;
        try_reserve_set(&mut keys, count, "USDC dictionary keys")?;
        for i in 0..count {
            checkpoint(self.ctx, i)?;
            let key = self.tables.string(reader.u32()?)?;
            if !keys.insert(key) {
                return Err(invalid("duplicate USDC dictionary key"));
            }
            let value = self.nested(reader, depth + 1)?;
            entries.push((Value::Text(owned_name(key, "", self.ctx)?), value));
        }
        Ok(Value::Dictionary(entries))
    }

    fn nested(&self, reader: &mut Reader<'_>, depth: usize) -> Result<Value<'a>, ImportError> {
        reader.forward()?;
        let rep = Rep::read(reader, self.end)?;
        self.decode(rep, depth)
    }

    fn variant_selections(&self, reader: &mut Reader<'_>) -> Result<Value<'a>, ImportError> {
        let count = reader.count()?;
        let mut rows = Reader::new(reader.take(size(count, 8)?)?);
        let mut entries = self.budget.array(count, "USDC variant selections")?;
        let mut keys = HashSet::new();
        let _keys = self
            .ctx
            .reserve_bytes("USDC variant keys", hash_bytes::<&str>(count)?)?;
        try_reserve_set(&mut keys, count, "USDC variant keys")?;
        for i in 0..count {
            checkpoint(self.ctx, i)?;
            let key = self.tables.string(rows.u32()?)?;
            if !keys.insert(key) {
                return Err(invalid("duplicate USDC variant selection"));
            }
            entries.push((
                Value::Text(owned_name(key, "", self.ctx)?),
                Value::Text(self.name(STRING, rows.u32()?)?),
            ));
        }
        Ok(Value::Dictionary(entries))
    }

    pub(super) fn time_samples(&self, rep: Rep, declared: &str) -> Result<Value<'a>, ImportError> {
        if rep.kind() != Rep::TIME_SAMPLES {
            return Err(invalid("USDC timeSamples field has a different value type"));
        }
        let mut reader = self.tables.value_reader(rep.payload())?;
        reader.forward()?;
        let times = Rep::read(&mut reader, self.end)?;
        if !(times.kind() == DOUBLE_VECTOR
            || times.kind() == Number::DOUBLE_KIND && times.is_array())
        {
            return Err(invalid(
                "USDC time samples do not have a double time-code vector",
            ));
        }
        reader.forward()?;
        let count = reader.count()?;
        let mut reps = Reader::new(reader.take(size(count, 8)?)?);
        let Value::Array(times) = self.decode(times, 0)? else {
            return Err(invalid("invalid USDC time-code array"));
        };
        if count != times.len() {
            return Err(invalid("USDC time and value counts differ"));
        }
        let mut samples = self.budget.array(count, "USDC time samples")?;
        let mut previous = f64::NEG_INFINITY;
        for time in times {
            let Value::Float(next) = time else {
                return Err(invalid("invalid USDC time code"));
            };
            if !next.is_finite() || next <= previous {
                return Err(invalid(
                    "USDC time codes must be finite and strictly increasing",
                ));
            }
            previous = next;
            let sample = self.attribute(Rep::read(&mut reps, self.end)?, declared)?;
            samples.push((time, sample));
        }
        Ok(Value::Dictionary(samples))
    }

    fn list_items(&self, reader: &mut Reader<'_>, kind: u8) -> Result<Value<'a>, ImportError> {
        match kind {
            TOKEN_LIST => self.indexed_array(reader, Self::TOKEN),
            STRING_LIST => self.indexed_array(reader, STRING),
            PATH_LIST => self.indexed_array(reader, names::PATH),
            REFERENCE_LIST | PAYLOAD_LIST => {
                let count = reader.count()?;
                let reference = kind == REFERENCE_LIST;
                if size(count, if reference { 32 } else { 24 })? > reader.remaining() {
                    return Err(invalid("USDC arc list exceeds the value area"));
                }
                let mut output = self.budget.array(count, "USDC composition arcs")?;
                for i in 0..count {
                    checkpoint(self.ctx, i)?;
                    output.push(self.reference(reader, reference)?);
                }
                Ok(Value::Array(output))
            }
            _ => Err(invalid("unsupported USDC list operation value type")),
        }
    }

    fn reference(
        &self,
        reader: &mut Reader<'_>,
        custom_data: bool,
    ) -> Result<Value<'a>, ImportError> {
        let asset = self.name(STRING, reader.u32()?)?;
        let target = self.tables.path(reader.u32()?, self.ctx)?;
        let (offset, scale) = layer_offset(reader)?;
        if custom_data && reader.count()? != 0 {
            return Err(invalid("USDC reference custom data is unsupported"));
        }
        Ok(Value::Reference(Reference {
            asset: (!asset.is_empty()).then_some(asset),
            target: (!target.is_empty()).then_some(target),
            offset,
            scale,
        }))
    }

    const TOKEN: u8 = Rep::TOKEN;
}

fn layer_offset(reader: &mut Reader<'_>) -> Result<(f64, f64), ImportError> {
    let offset = f64::from_bits(reader.u64()?);
    let scale = f64::from_bits(reader.u64()?);
    if !offset.is_finite() || !scale.is_finite() || scale == 0.0 {
        return Err(invalid("invalid USDC layer offset"));
    }
    Ok((offset, scale))
}

fn require_field_type(key: &str, rep: Rep) -> Result<(), ImportError> {
    let kind = rep.kind();
    let valid = match key {
        "active" | "hidden" | "instanceable" => kind == 1,
        "metersPerUnit" | "timeCodesPerSecond" | "framesPerSecond" | "startTimeCode"
        | "endTimeCode" => kind == Number::DOUBLE_KIND,
        "defaultPrim" | "upAxis" | "kind" | "interpolation" => kind == Rep::TOKEN,
        "references" => kind == REFERENCE_LIST,
        "payload" => matches!(kind, PAYLOAD | PAYLOAD_LIST),
        "inheritPaths" | "specializes" => kind == PATH_LIST,
        "variantSelection" => kind == VARIANT_SELECTION,
        "variantSetNames" => kind == STRING_LIST,
        _ => return Ok(()),
    };
    if !valid || rep.is_array() {
        return Err(invalid("incorrect value type for USDC schema field"));
    }
    Ok(())
}

mod names {
    // Path indices appear in vectors and list operations, with no scalar type ID.
    pub(super) const PATH: u8 = 0;
}

fn list_type(kind: u8) -> bool {
    matches!(
        kind,
        TOKEN_LIST | STRING_LIST | PATH_LIST | REFERENCE_LIST | PAYLOAD_LIST
    )
}

const LIST_OPERATIONS: [(u8, Option<ListOp>); 6] = [
    (1 << 1, None),
    (1 << 2, Some(ListOp::Add)),
    (1 << 5, Some(ListOp::Prepend)),
    (1 << 6, Some(ListOp::Append)),
    (1 << 3, Some(ListOp::Delete)),
    (1 << 4, Some(ListOp::Reorder)),
];

struct ListHeader(u8);

impl ListHeader {
    fn read(reader: &mut Reader<'_>) -> Result<Self, ImportError> {
        let header = reader.u8()?;
        let explicit = header & 1 != 0;
        if header & 0x80 != 0 || explicit && header & !3 != 0 || !explicit && header & 2 != 0 {
            return Err(invalid("invalid USDC list operation flags"));
        }
        Ok(Self(header & !1))
    }

    fn empty(&self) -> bool {
        self.0 == 0
    }

    fn take(&mut self, bit: u8) -> bool {
        let present = self.0 & bit != 0;
        self.0 &= !bit;
        present
    }
}

fn attribute_rep(rep: Rep, name: &str) -> Result<(), ImportError> {
    if rep.kind() == VALUE_BLOCK {
        return Ok(());
    }
    let base = name.strip_suffix("[]");
    let array = base.is_some();
    let kind = match base.unwrap_or(name) {
        "bool" => 1,
        "uchar" => 2,
        "int" => 3,
        "uint" => 4,
        "int64" => 5,
        "uint64" => 6,
        "half" => 7,
        "float" => 8,
        "double" => 9,
        "string" => STRING,
        "token" => Rep::TOKEN,
        "asset" => ASSET,
        "matrix2d" => 13,
        "matrix3d" => 14,
        "matrix4d" | "frame4d" => 15,
        "quatd" => 16,
        "quatf" => 17,
        "quath" => 18,
        "double2" | "texCoord2d" => 19,
        "float2" | "texCoord2f" => 20,
        "half2" | "texCoord2h" => 21,
        "int2" => 22,
        "double3" | "point3d" | "vector3d" | "normal3d" | "color3d" | "texCoord3d" => 23,
        "float3" | "point3f" | "vector3f" | "normal3f" | "color3f" | "texCoord3f" => 24,
        "half3" | "point3h" | "vector3h" | "normal3h" | "color3h" | "texCoord3h" => 25,
        "int3" => 26,
        "double4" | "color4d" => 27,
        "float4" | "color4f" => 28,
        "half4" | "color4h" => 29,
        "int4" => 30,
        _ => return Err(invalid("unsupported USDC declared attribute type")),
    };
    if array != rep.is_array() || kind != rep.kind() {
        return Err(invalid(
            "USDC attribute value disagrees with its declared type",
        ));
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Shape {
    Scalar(Number),
    Vector(Number, usize),
    Quaternion(Number),
    Matrix(usize),
}

impl Shape {
    fn for_kind(kind: u8) -> Option<Self> {
        use Number::{Bool, Byte, Double, Float, Half, Int, Long, UInt, ULong};
        let shape = match kind {
            1 => Self::Scalar(Bool),
            2 => Self::Scalar(Byte),
            3 => Self::Scalar(Int),
            4 => Self::Scalar(UInt),
            5 => Self::Scalar(Long),
            6 => Self::Scalar(ULong),
            7 => Self::Scalar(Half),
            8 => Self::Scalar(Float),
            9 => Self::Scalar(Double),
            13..=15 => Self::Matrix(usize::from(kind - 11)),
            16 => Self::Quaternion(Double),
            17 => Self::Quaternion(Float),
            18 => Self::Quaternion(Half),
            19..=30 => {
                let i = usize::from(kind - 19);
                Self::Vector([Double, Float, Half, Int][i % 4], i / 4 + 2)
            }
            _ => return None,
        };
        Some(shape)
    }

    fn width(self) -> usize {
        match self {
            Self::Scalar(number) => number.width(),
            Self::Vector(number, lanes) => lanes * number.width(),
            Self::Quaternion(number) => 4 * number.width(),
            Self::Matrix(edge) => edge * edge * Number::Double.width(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Number {
    Bool,
    Byte,
    Int,
    UInt,
    Long,
    ULong,
    Half,
    Float,
    Double,
}

impl Number {
    const DOUBLE_KIND: u8 = 9;

    fn width(self) -> usize {
        match self {
            Self::Bool | Self::Byte => 1,
            Self::Half => 2,
            Self::Int | Self::UInt | Self::Float => 4,
            Self::Long | Self::ULong | Self::Double => 8,
        }
    }

    fn read(self, reader: &mut Reader<'_>) -> Result<Value<'static>, ImportError> {
        Ok(match self {
            Self::Bool => match reader.u8()? {
                0 => Value::Bool(false),
                1 => Value::Bool(true),
                _ => return Err(invalid("USDC boolean is not zero or one")),
            },
            Self::Byte => Value::Integer(i64::from(reader.u8()?)),
            Self::Int => Value::Integer(i64::from(reader.u32()? as i32)),
            Self::UInt => Value::Integer(i64::from(reader.u32()?)),
            Self::Long => Value::Integer(reader.u64()? as i64),
            Self::ULong => return unsigned(reader.u64()?),
            Self::Half => Value::Float(half(reader.u16()?)),
            Self::Float => Value::Float(f64::from(f32::from_bits(reader.u32()?))),
            Self::Double => Value::Float(f64::from_bits(reader.u64()?)),
        })
    }

    fn widen_integer(self, value: i32) -> Value<'static> {
        match self {
            Self::Half => {
                // The writer's half/integer transform uses representable integral half values.
                Value::Float(f64::from(value))
            }
            Self::Float => Value::Float(f64::from(value as f32)),
            Self::Double => Value::Float(f64::from(value)),
            _ => Value::Integer(i64::from(value)),
        }
    }
}

fn unsigned(value: u64) -> Result<Value<'static>, ImportError> {
    Ok(Value::Integer(i64::try_from(value).map_err(|_| {
        invalid("USDC unsigned integer is outside the shared layer's range")
    })?))
}

fn half(bits: u16) -> f64 {
    let fraction = f64::from(bits & 0x03ff);
    let exp = i32::from(bits >> 10 & 0x1f);
    let magnitude = match exp {
        0 => fraction * (1.0 / 16_777_216.0),
        31 if fraction == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        _ => (1.0 + fraction / 1024.0) * f64::from_bits(((exp + 1008) as u64) << 52),
    };
    if bits & 0x8000 == 0 {
        magnitude
    } else {
        -magnitude
    }
}
