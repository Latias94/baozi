use baozi_import::ImportError;

use crate::{
    layer::{
        Field, ListOp, Reference, Value,
        paths::{self, PathEdits},
        push,
    },
    usdc::{Reader, checkpoint, invalid, owned_name, size},
};

use super::{
    LAYER_OFFSETS, Number, PAYLOAD, RELOCATES, Rep, STRING, STRING_VECTOR, Shape,
    VARIANT_SELECTION, Values, names,
};

const TOKEN_LIST: u8 = 32;
const STRING_LIST: u8 = 33;
const PATH_LIST: u8 = 34;
const REFERENCE_LIST: u8 = 35;
const INT_LIST: u8 = 36;
const INT64_LIST: u8 = 37;
const UINT_LIST: u8 = 38;
const UINT64_LIST: u8 = 39;
const PAYLOAD_LIST: u8 = 55;

impl<'t, 'a, 'io> Values<'t, 'a, 'io> {
    pub(in crate::usdc) fn field(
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
            "layerRelocates" => "relocates",
            _ => key,
        };
        if list_type(rep.kind()) {
            let mut reader = self.tables.value_reader(rep.payload())?;
            let mut header = ListHeader::read(&mut reader)?;
            if header.empty() {
                if !header.explicit {
                    return Ok(());
                }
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

    pub(in crate::usdc) fn path_list(
        &self,
        rep: Rep,
    ) -> Result<Option<(Value<'a>, Option<ListOp>)>, ImportError> {
        if rep.kind() != PATH_LIST || rep.is_array() {
            return Err(invalid(
                "USDC relationship or connection is missing a path list",
            ));
        }
        let mut reader = self.tables.value_reader(rep.payload())?;
        let mut header = ListHeader::read(&mut reader)?;
        if header.empty() {
            return Ok(header.explicit.then_some((Value::Array(Vec::new()), None)));
        }
        if header.bits.count_ones() > 1 {
            return Ok(Some((self.combined_paths(&mut reader, header)?, None)));
        }
        for (bit, operation) in LIST_OPERATIONS {
            if header.take(bit) {
                return Ok(Some((self.list_items(&mut reader, PATH_LIST)?, operation)));
            }
        }
        Ok(header.explicit.then_some((Value::Array(Vec::new()), None)))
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

        let [_, added, prepended, appended, _, ordered] = groups;
        paths::combine(
            PathEdits {
                added,
                prepended,
                appended,
                ordered,
            },
            |&id| id,
            |&id| {
                self.tables
                    .path(u32::from_le_bytes(id), self.ctx)
                    .map(Value::Path)
            },
            self.budget,
            self.ctx,
        )
    }

    pub(in crate::usdc) fn sublayers(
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
            arcs.push(
                Reference {
                    asset: Some(asset),
                    target: None,
                    offset,
                    scale,
                }
                .into_value(self.budget)?,
            );
        }
        Ok(Value::Array(arcs))
    }

    fn list_items(&self, reader: &mut Reader<'_>, kind: u8) -> Result<Value<'a>, ImportError> {
        match kind {
            TOKEN_LIST => self.indexed_array(reader, Self::TOKEN),
            STRING_LIST => self.indexed_array(reader, STRING),
            PATH_LIST => self.indexed_array(reader, names::PATH),
            INT_LIST => self.raw_array(reader, Shape::Scalar(Number::Int)),
            INT64_LIST => self.raw_array(reader, Shape::Scalar(Number::Long)),
            UINT_LIST => self.raw_array(reader, Shape::Scalar(Number::UInt)),
            UINT64_LIST => self.raw_array(reader, Shape::Scalar(Number::ULong)),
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

    pub(super) fn reference(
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
        Reference {
            asset: (!asset.is_empty()).then_some(asset),
            target: (!target.is_empty()).then_some(target),
            offset,
            scale,
        }
        .into_value(self.budget)
    }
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
        "inactiveIds" => kind == INT64_LIST,
        "payload" => matches!(kind, PAYLOAD | PAYLOAD_LIST),
        "inheritPaths" | "specializes" => kind == PATH_LIST,
        "variantSelection" => kind == VARIANT_SELECTION,
        "variantSetNames" => kind == STRING_LIST,
        "layerRelocates" => kind == RELOCATES,
        _ => return Ok(()),
    };
    if !valid || rep.is_array() {
        return Err(invalid("incorrect value type for USDC schema field"));
    }
    Ok(())
}

fn list_type(kind: u8) -> bool {
    matches!(kind, TOKEN_LIST..=UINT64_LIST | PAYLOAD_LIST)
}

const LIST_OPERATIONS: [(u8, Option<ListOp>); 6] = [
    (1 << 1, None),
    (1 << 2, Some(ListOp::Add)),
    (1 << 5, Some(ListOp::Prepend)),
    (1 << 6, Some(ListOp::Append)),
    (1 << 3, Some(ListOp::Delete)),
    (1 << 4, Some(ListOp::Reorder)),
];

struct ListHeader {
    bits: u8,
    explicit: bool,
}

impl ListHeader {
    fn read(reader: &mut Reader<'_>) -> Result<Self, ImportError> {
        let header = reader.u8()?;
        let explicit = header & 1 != 0;
        if header & 0x80 != 0 || explicit && header & !3 != 0 || !explicit && header & 2 != 0 {
            return Err(invalid("invalid USDC list operation flags"));
        }
        Ok(Self {
            bits: header & !1,
            explicit,
        })
    }

    fn empty(&self) -> bool {
        self.bits == 0
    }

    fn take(&mut self, bit: u8) -> bool {
        let present = self.bits & bit != 0;
        self.bits &= !bit;
        present
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_header_distinguishes_non_explicit_and_explicit_empty_ops() {
        let non_explicit = ListHeader::read(&mut Reader::new(&[0u8])).unwrap();
        assert!(non_explicit.empty());
        assert!(!non_explicit.explicit);

        let explicit_empty = ListHeader::read(&mut Reader::new(&[1u8])).unwrap();
        assert!(explicit_empty.empty());
        assert!(explicit_empty.explicit);

        let explicit_items = ListHeader::read(&mut Reader::new(&[3u8])).unwrap();
        assert!(!explicit_items.empty());
        assert!(explicit_items.explicit);
    }
}
