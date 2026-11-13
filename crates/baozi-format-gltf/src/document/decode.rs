use super::schema::*;
use crate::GltfFailure;
use crate::json_syntax::{
    DecodedScalars, IndexedValue, JsonIndex, SourceMember, ValueId, ValueKind,
};
use baozi_import::ImportWorkClass;
use baozi_import::ParseContext;
use baozi_import::ParseResult;

#[cfg(test)]
mod tests;

// Document views may be shorter than the session supplying admitted storage.
// Keep execution explicit so decoded rows never retain an execution-region borrow.
pub(super) struct Decoder<'a, 'scope> {
    pub(super) bytes: &'scope [u8],
    pub(super) index: &'a JsonIndex<'scope>,
}

impl<'a, 'scope> Decoder<'a, 'scope> {
    fn invalid<'session: 'scope>(
        &self,
        reason: &'static str,
        ctx: &mut ParseContext<'session, '_>,
    ) -> baozi_import::ParseFailure {
        ctx.format_failure(GltfFailure::invalid_document(reason))
    }

    fn value(&self, id: ValueId) -> &IndexedValue {
        &self.index.values.as_slice()[id]
    }

    fn kind<'session: 'scope>(
        &self,
        id: ValueId,
        kind: ValueKind,
        reason: &'static str,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<()> {
        if self.value(id).kind == kind {
            Ok(())
        } else {
            Err(self.invalid(reason, ctx))
        }
    }

    pub(super) fn object<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<()> {
        self.kind(
            id,
            ValueKind::Object,
            "glTF schema field requires an object",
            ctx,
        )
    }

    pub(super) fn field<'session: 'scope>(
        &self,
        object: ValueId,
        key: SourceMember,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Option<ValueId>> {
        self.object(object, ctx)?;
        let key_limit = (key.as_str().len() + 1) * 12;
        for id in self.children(object) {
            let value = self.value(id);
            // Preserve the original per-candidate charge before comparing the retained tag.
            let amount = (value.key_end - value.key_start).min(key_limit);
            ctx.charge(ImportWorkClass::WorkUnits, amount as u64)?;
            if value.member == Some(key) {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    fn fields<'session: 'scope, const N: usize>(
        &self,
        object: ValueId,
        keys: [SourceMember; N],
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<[Option<ValueId>; N]> {
        self.object(object, ctx)?;
        let mut selected = [None; N];
        let mut children = self.children(object);
        let mut remaining = self.value(object).child_count;
        while remaining != 0 {
            let count = remaining.min(32);
            // Each admitted member follows one link and compares at most N fixed tags.
            ctx.charge(ImportWorkClass::WorkUnits, ((N + 1) * count) as u64)?;
            for _ in 0..count {
                let id = children
                    .next()
                    .expect("admitted child count matches the indexed siblings");
                if let Some(member) = self.value(id).member
                    && let Some(slot) = keys.iter().position(|key| *key == member)
                {
                    selected[slot].get_or_insert(id);
                }
            }
            remaining -= count;
        }
        Ok(selected)
    }

    fn required_value<'session: 'scope>(
        &self,
        value: Option<ValueId>,
        key: SourceMember,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<ValueId> {
        value.ok_or_else(|| self.invalid(key.as_str(), ctx))
    }

    fn required<'session: 'scope>(
        &self,
        object: ValueId,
        key: SourceMember,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<ValueId> {
        self.field(object, key, ctx)?
            .ok_or_else(|| self.invalid(key.as_str(), ctx))
    }

    fn children(&self, id: ValueId) -> impl Iterator<Item = ValueId> + '_ {
        std::iter::successors(self.value(id).first_child, |&id| {
            self.value(id).next_sibling
        })
    }

    fn raw_str<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<&'scope str> {
        let value = self.value(id);
        std::str::from_utf8(&self.bytes[value.start..value.end])
            .map_err(|_| self.invalid("invalid admitted UTF-8", ctx))
    }

    fn text_range<'session: 'scope>(
        &self,
        start: usize,
        end: usize,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Text<'scope>> {
        const CHUNK: usize = crate::parser::BYTE_POLL_INTERVAL;
        let bytes = &self.bytes[start..end];
        let mut escaped = false;
        for chunk in bytes.chunks(CHUNK) {
            ctx.charge(ImportWorkClass::WorkUnits, chunk.len() as u64)?;
            escaped |= chunk.contains(&b'\\');
        }
        if !escaped {
            return Ok(Text::Borrowed(
                std::str::from_utf8(bytes)
                    .map_err(|_| self.invalid("invalid admitted string", ctx))?,
            ));
        }
        let mut scalars = DecodedScalars::new(self.bytes, start, end);
        let mut admitted = start;
        let mut decoded_len = 0usize;
        while scalars.position() < end {
            // A surrogate pair consumes at most 12 raw bytes and stays indivisible.
            if scalars.position().saturating_add(12).min(end) > admitted {
                let len = (end - admitted).min(CHUNK);
                ctx.charge(ImportWorkClass::WorkUnits, len as u64)?;
                admitted += len;
            }
            let scalar = scalars
                .next_scalar()
                .map_err(|()| self.invalid("invalid admitted escape", ctx))?
                .and_then(char::from_u32)
                .ok_or_else(|| self.invalid("invalid admitted scalar", ctx))?;
            decoded_len = decoded_len
                .checked_add(scalar.len_utf8())
                .ok_or_else(|| ctx.allocation_failure("gltf-document-escaped-string"))?;
        }
        // Admit the exact decoded capacity before the first owned byte.
        let mut decoded = ctx.string("gltf-document-escaped-string");
        ctx.reserve_string(&mut decoded, decoded_len)?;
        let mut scalars = DecodedScalars::new(self.bytes, start, end);
        let mut admitted = start;
        let mut buffer = [0_u8; CHUNK];
        let mut len = 0;
        while scalars.position() < end {
            if scalars.position().saturating_add(12).min(end) > admitted {
                let count = (end - admitted).min(CHUNK);
                ctx.charge(ImportWorkClass::WorkUnits, count as u64)?;
                admitted += count;
            }
            let scalar = scalars
                .next_scalar()
                .map_err(|()| self.invalid("invalid admitted escape", ctx))?
                .and_then(char::from_u32)
                .ok_or_else(|| self.invalid("invalid admitted scalar", ctx))?;
            let mut encoded = [0; 4];
            let text = scalar.encode_utf8(&mut encoded);
            if len + text.len() > buffer.len() {
                let text = std::str::from_utf8(&buffer[..len])
                    .map_err(|_| self.invalid("invalid decoded string", ctx))?;
                ctx.append(&mut decoded, text)?;
                len = 0;
            }
            buffer[len..len + text.len()].copy_from_slice(text.as_bytes());
            len += text.len();
        }
        let text = std::str::from_utf8(&buffer[..len])
            .map_err(|_| self.invalid("invalid decoded string", ctx))?;
        ctx.append(&mut decoded, text)?;
        Ok(Text::Decoded(decoded))
    }

    fn text<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Text<'scope>> {
        self.kind(
            id,
            ValueKind::String,
            "glTF schema field requires a string",
            ctx,
        )?;
        let value = self.value(id);
        self.text_range(value.start + 1, value.end - 1, ctx)
    }

    fn name<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Option<Text<'scope>>> {
        self.field(id, SourceMember::Name, ctx)?
            .map(|id| self.text(id, ctx))
            .transpose()
    }

    pub(super) fn uint<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<u64> {
        self.kind(
            id,
            ValueKind::Number,
            "glTF schema field requires an unsigned integer",
            ctx,
        )?;
        let value = self.value(id);
        let bytes = self
            .bytes
            .get(value.start..value.end)
            .ok_or_else(|| self.invalid("invalid admitted number range", ctx))?;
        super::integer::unsigned(ctx, bytes)
    }

    fn size<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<u64> {
        let value = self.uint(id, ctx)?;
        usize::try_from(value).map_err(|_| {
            self.invalid(
                "glTF byte length, count or offset exceeds the host index domain",
                ctx,
            )
        })?;
        Ok(value)
    }

    fn id<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Index> {
        let value = self.uint(id, ctx)?;
        Ok(Index(u32::try_from(value).map_err(|_| {
            self.invalid("glTF reference exceeds the U32 domain", ctx)
        })?))
    }

    fn optional_id<'session: 'scope>(
        &self,
        object: ValueId,
        key: SourceMember,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Option<Index>> {
        self.field(object, key, ctx)?
            .map(|id| self.id(id, ctx))
            .transpose()
    }

    fn required_id<'session: 'scope>(
        &self,
        object: ValueId,
        key: SourceMember,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Index> {
        self.id(self.required(object, key, ctx)?, ctx)
    }

    fn number<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<f64> {
        self.kind(
            id,
            ValueKind::Number,
            "glTF schema field requires a number",
            ctx,
        )?;
        let text = self.raw_str(id, ctx)?;

        let value = {
            ctx.charge_batch([(ImportWorkClass::WorkUnits, text.len() as u64)])?;
            text.parse::<f64>()
        }
        .map_err(|_| self.invalid("glTF number is invalid", ctx))?;
        if !value.is_finite() {
            return Err(self.invalid("glTF number exceeds the JSON number domain", ctx));
        }
        Ok(value)
    }

    fn float<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<f32> {
        Ok(self.number(id, ctx)? as f32)
    }

    fn float_or<'session: 'scope>(
        &self,
        object: ValueId,
        key: SourceMember,
        default: f32,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<f32> {
        self.field(object, key, ctx)?
            .map_or(Ok(default), |id| self.float(id, ctx))
    }

    fn boolean_or<'session: 'scope>(
        &self,
        object: ValueId,
        key: SourceMember,
        default: bool,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<bool> {
        self.boolean_value_or(self.field(object, key, ctx)?, default, ctx)
    }

    fn boolean_value_or<'session: 'scope>(
        &self,
        value: Option<ValueId>,
        default: bool,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<bool> {
        let Some(id) = value else {
            return Ok(default);
        };
        self.kind(
            id,
            ValueKind::Bool,
            "glTF schema field requires a boolean",
            ctx,
        )?;
        Ok(self.raw_str(id, ctx)? == "true")
    }

    fn fixed<'session: 'scope, const N: usize>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<[f32; N]> {
        self.kind(
            id,
            ValueKind::Array,
            "glTF fixed vector requires an array",
            ctx,
        )?;
        if self.value(id).child_count != N {
            return Err(self.invalid("glTF fixed vector has the wrong length", ctx));
        }
        let mut result = [0.; N];
        for (value, id) in result.iter_mut().zip(self.children(id)) {
            *value = self.float(id, ctx)?;
        }
        Ok(result)
    }

    fn fixed_default<'session: 'scope, const N: usize>(
        &self,
        object: ValueId,
        key: SourceMember,
        default: [f32; N],
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<[f32; N]> {
        self.field(object, key, ctx)?
            .map_or(Ok(default), |id| self.fixed(id, ctx))
    }

    fn list<'session: 'scope, T>(
        &self,
        id: Option<ValueId>,
        decode: impl Fn(ValueId, &mut ParseContext<'session, '_>) -> ParseResult<T>,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<List<'scope, T>> {
        let mut list = ctx.vec("gltf-document-table");
        if let Some(id) = id {
            self.kind(
                id,
                ValueKind::Array,
                "glTF schema field requires an array",
                ctx,
            )?;
            let count = self.value(id).child_count;
            u32::try_from(count)
                .map_err(|_| self.invalid("glTF table exceeds the U32 domain", ctx))?;
            ctx.reserve(&mut list, count)?;

            let mut children = self.children(id);
            for _ordinal in 0..count {
                let id = {
                    ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                    children.next()
                }
                .ok_or_else(|| self.invalid("glTF table child count is inconsistent", ctx))?;
                list.try_push_reserved(decode(id, ctx)?)?;
            }
        }
        Ok(List(list))
    }

    fn weights<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Option<List<'scope, f32>>> {
        self.field(id, SourceMember::Weights, ctx)?
            .map(|id| self.list(Some(id), |id, ctx| self.float(id, ctx), ctx))
            .transpose()
    }

    fn enum_text<'session: 'scope, T>(
        &self,
        id: ValueId,
        choices: &[(&str, T)],
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<T>
    where
        T: Copy,
    {
        let text = self.text(id, ctx)?;
        choices
            .iter()
            .find(|(key, _)| *key == text.as_str())
            .map(|(_, value)| *value)
            .ok_or_else(|| self.invalid("glTF schema string enum is invalid", ctx))
    }

    fn enum_uint<'session: 'scope, T: Copy>(
        &self,
        id: ValueId,
        choices: &[(u64, T)],
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<T> {
        let number = self.uint(id, ctx)?;
        choices
            .iter()
            .find(|(key, _)| *key == number)
            .map(|(_, value)| *value)
            .ok_or_else(|| self.invalid("glTF schema numeric enum is invalid", ctx))
    }

    fn component<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<accessor::ComponentType> {
        use accessor::ComponentType::*;
        self.enum_uint(
            id,
            &[
                (5120, I8),
                (5121, U8),
                (5122, I16),
                (5123, U16),
                (5125, U32),
                (5126, F32),
            ],
            ctx,
        )
    }

    fn bounds<'session: 'scope>(
        &self,
        value: Option<ValueId>,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Option<accessor::Bounds>> {
        let Some(id) = value else {
            return Ok(None);
        };
        self.kind(
            id,
            ValueKind::Array,
            "glTF accessor bounds require an array",
            ctx,
        )?;
        let mut bounds = accessor::Bounds {
            values: [0.; 16],
            len: 0,
        };
        if self.value(id).child_count <= 16 {
            bounds.len = self.value(id).child_count;
            for (slot, child) in bounds.values.iter_mut().zip(self.children(id)) {
                if self.value(child).kind != ValueKind::Number {
                    bounds.len = 0;
                    break;
                }
                *slot = self.number(child, ctx)?;
            }
        }
        Ok(Some(bounds))
    }

    fn accessor<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<accessor::Accessor> {
        use accessor::Type::*;
        let [
            name,
            view,
            offset,
            count,
            component,
            kind,
            normalized,
            sparse,
            min,
            max,
        ] = self.fields(
            id,
            [
                SourceMember::Name,
                SourceMember::BufferView,
                SourceMember::ByteOffset,
                SourceMember::Count,
                SourceMember::ComponentType,
                SourceMember::Type,
                SourceMember::Normalized,
                SourceMember::Sparse,
                SourceMember::Min,
                SourceMember::Max,
            ],
            ctx,
        )?;
        let _name = name.map(|id| self.text(id, ctx)).transpose()?;
        Ok(accessor::Accessor {
            source_value: id,
            buffer_view: view.map(|id| self.id(id, ctx)).transpose()?,
            byte_offset: offset.map(|id| self.size(id, ctx)).transpose()?,
            count: self.size(self.required_value(count, SourceMember::Count, ctx)?, ctx)?,
            component_type: self.component(
                self.required_value(component, SourceMember::ComponentType, ctx)?,
                ctx,
            )?,
            type_: self.enum_text(
                self.required_value(kind, SourceMember::Type, ctx)?,
                &[
                    ("SCALAR", Scalar),
                    ("VEC2", Vec2),
                    ("VEC3", Vec3),
                    ("VEC4", Vec4),
                    ("MAT2", Mat2),
                    ("MAT3", Mat3),
                    ("MAT4", Mat4),
                ],
                ctx,
            )?,
            normalized: self.boolean_value_or(normalized, false, ctx)?,
            sparse: sparse.map(|id| self.sparse(id, ctx)).transpose()?,
            min: self.bounds(min, ctx)?,
            max: self.bounds(max, ctx)?,
        })
    }

    fn sparse<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<accessor::Sparse> {
        let [indices, values, count] = self.fields(
            id,
            [
                SourceMember::Indices,
                SourceMember::Values,
                SourceMember::Count,
            ],
            ctx,
        )?;
        let indices = self.required_value(indices, SourceMember::Indices, ctx)?;
        let values = self.required_value(values, SourceMember::Values, ctx)?;
        let [index_view, index_offset, component] = self.fields(
            indices,
            [
                SourceMember::BufferView,
                SourceMember::ByteOffset,
                SourceMember::ComponentType,
            ],
            ctx,
        )?;
        let component_type = self.component(
            self.required_value(component, SourceMember::ComponentType, ctx)?,
            ctx,
        )?;
        if !matches!(
            component_type,
            accessor::ComponentType::U8
                | accessor::ComponentType::U16
                | accessor::ComponentType::U32
        ) {
            return Err(self.invalid(
                "glTF sparse indices must use unsigned integer components",
                ctx,
            ));
        }
        Ok(accessor::Sparse {
            count: self.size(self.required_value(count, SourceMember::Count, ctx)?, ctx)?,
            indices: accessor::Indices {
                buffer_view: self.id(
                    self.required_value(index_view, SourceMember::BufferView, ctx)?,
                    ctx,
                )?,
                byte_offset: index_offset.map_or(Ok(0), |id| self.size(id, ctx))?,
                component_type,
            },
            values: {
                let [view, offset] = self.fields(
                    values,
                    [SourceMember::BufferView, SourceMember::ByteOffset],
                    ctx,
                )?;
                accessor::Values {
                    buffer_view: self.id(
                        self.required_value(view, SourceMember::BufferView, ctx)?,
                        ctx,
                    )?,
                    byte_offset: offset.map_or(Ok(0), |id| self.size(id, ctx))?,
                }
            },
        })
    }

    fn semantic<'session: 'scope>(
        &self,
        child: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<mesh::Semantic> {
        use mesh::Semantic::*;
        let value = self.value(child);
        let key = self.text_range(value.key_start + 1, value.key_end - 1, ctx)?;
        Ok(match key.as_str() {
            "POSITION" => Positions,
            "NORMAL" => Normals,
            "TANGENT" => Tangents,
            key if key.starts_with('_') => {
                let mut qualified = ctx.string("gltf-custom-semantic");
                ctx.append(&mut qualified, "gltf:")?;
                ctx.append(&mut qualified, key)?;
                Custom(
                    baozi_import::authoring::CustomAttributeSemantic::new(qualified.as_str())
                        .map_err(|error| {
                            ctx.format_failure(GltfFailure::unsupported(
                                "custom-attribute-name",
                                format_args!(
                                    "glTF custom attribute name cannot be retained: {error}"
                                ),
                            ))
                        })?,
                )
            }
            key => {
                let (name, set) = key
                    .rsplit_once('_')
                    .ok_or_else(|| self.invalid("glTF attribute semantic is invalid", ctx))?;
                let set = super::mesh_encoding::attribute_set_index(set)
                    .ok_or_else(|| self.invalid("glTF attribute semantic set is invalid", ctx))?;
                match name {
                    "COLOR" => Colors(set),
                    "TEXCOORD" => TexCoords(set),
                    "JOINTS" => Joints(set),
                    "WEIGHTS" => Weights(set),
                    _ => return Err(self.invalid("glTF attribute semantic is invalid", ctx)),
                }
            }
        })
    }

    fn primitive<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<mesh::Primitive<'scope>> {
        use mesh::Mode::*;
        let attributes_id = self.required(id, SourceMember::Attributes, ctx)?;
        self.object(attributes_id, ctx)?;
        let mut attributes = ctx.vec("gltf-document-attributes");
        ctx.reserve(&mut attributes, self.value(attributes_id).child_count)?;

        for child in self.children(attributes_id) {
            let semantic = self.semantic(child, ctx)?;
            let accessor = self.id(child, ctx)?;
            {
                ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                attributes.try_push_reserved((semantic, accessor))
            }?;
        }
        {
            let mut comparisons = 0usize;
            attributes.try_sort_unstable_by(|a, b| -> ParseResult<_> {
                if comparisons.is_multiple_of(baozi_import::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS) {
                    ctx.poll()?;
                }

                let ordering = {
                    ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                    a.0.cmp(&b.0)
                };
                comparisons += 1;
                Ok(ordering)
            })
        }?;
        {
            for (ordinal, pair) in attributes.as_slice().windows(2).enumerate() {
                if ordinal.is_multiple_of(baozi_import::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS) {
                    ctx.poll()?;
                }
                let duplicate = {
                    ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                    pair[0].0 == pair[1].0
                };
                #[cfg(test)]
                crate::control_tests::semantic_pair_completed(ordinal + 1);
                if duplicate {
                    return Err(ctx.format_failure(GltfFailure::invalid_document(
                        "duplicate glTF attribute semantic",
                    )));
                }
            }
        };
        Ok(mesh::Primitive {
            source_value: id,
            attributes: mesh::Attributes(List(attributes)),
            indices: self.optional_id(id, SourceMember::Indices, ctx)?,
            material: self.optional_id(id, SourceMember::Material, ctx)?,
            mode: self
                .field(id, SourceMember::Mode, ctx)?
                .map_or(Ok(Triangles), |id| {
                    self.enum_uint(
                        id,
                        &[
                            (0, Points),
                            (1, Lines),
                            (2, LineLoop),
                            (3, LineStrip),
                            (4, Triangles),
                            (5, TriangleStrip),
                            (6, TriangleFan),
                        ],
                        ctx,
                    )
                })?,
            targets: self
                .field(id, SourceMember::Targets, ctx)?
                .map(|id| self.list(Some(id), |id, ctx| self.morph_target(id, ctx), ctx))
                .transpose()?,
        })
    }

    fn morph_target<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<mesh::MorphTarget<'scope>> {
        self.object(id, ctx)?;
        let mut unknown = ctx.vec("gltf-document-morph-semantics");
        let mut positions = None;
        let mut normals = None;
        let mut tangents = None;
        for child in self.children(id) {
            let value = self.value(child);
            let key = self.text_range(value.key_start + 1, value.key_end - 1, ctx)?;
            let slot = match key.as_str() {
                "POSITION" => &mut positions,
                "NORMAL" => &mut normals,
                "TANGENT" => &mut tangents,
                _ => {
                    {
                        let value = (key, self.id(child, ctx)?);
                        ctx.push(&mut unknown, value)
                    }?;
                    continue;
                }
            };
            *slot = Some(self.id(child, ctx)?);
        }
        Ok(mesh::MorphTarget {
            positions,
            normals,
            tangents,
            other_attributes: mesh::UnknownAttributes(List(unknown)),
        })
    }

    fn texture_info<'session: 'scope>(
        &self,
        id: ValueId,
        strength_key: Option<SourceMember>,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<texture::Info> {
        let transform = self
            .field(id, SourceMember::Extensions, ctx)?
            .map(|id| self.field(id, SourceMember::KhrTextureTransform, ctx))
            .transpose()?
            .flatten();
        Ok(texture::Info {
            index: self.required_id(id, SourceMember::Index, ctx)?,
            tex_coord: self
                .field(id, SourceMember::TexCoord, ctx)?
                .map_or(Ok(0), |id| self.id(id, ctx).map(|id| id.0))?,
            strength: strength_key.map_or(Ok(1.), |key| self.float_or(id, key, 1., ctx))?,
            transform,
        })
    }

    fn pbr<'session: 'scope>(
        &self,
        id: Option<ValueId>,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Pbr> {
        let Some(id) = id else {
            return Ok(Pbr {
                base_color_factor: [1.; 4],
                metallic_factor: 1.,
                roughness_factor: 1.,
                base_color_texture: None,
                metallic_roughness_texture: None,
            });
        };
        Ok(Pbr {
            base_color_factor: self.fixed_default(
                id,
                SourceMember::BaseColorFactor,
                [1.; 4],
                ctx,
            )?,
            metallic_factor: self.float_or(id, SourceMember::MetallicFactor, 1., ctx)?,
            roughness_factor: self.float_or(id, SourceMember::RoughnessFactor, 1., ctx)?,
            base_color_texture: self
                .field(id, SourceMember::BaseColorTexture, ctx)?
                .map(|id| self.texture_info(id, None, ctx))
                .transpose()?,
            metallic_roughness_texture: self
                .field(id, SourceMember::MetallicRoughnessTexture, ctx)?
                .map(|id| self.texture_info(id, None, ctx))
                .transpose()?,
        })
    }

    fn material<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Material<'scope>> {
        Ok(Material {
            source_value: id,
            name: self.name(id, ctx)?,
            pbr_metallic_roughness: self.pbr(
                self.field(id, SourceMember::PbrMetallicRoughness, ctx)?,
                ctx,
            )?,
            emissive_factor: self.fixed_default(id, SourceMember::EmissiveFactor, [0.; 3], ctx)?,
            alpha_mode: self.field(id, SourceMember::AlphaMode, ctx)?.map_or(
                Ok(AlphaMode::Opaque),
                |id| {
                    self.enum_text(
                        id,
                        &[
                            ("OPAQUE", AlphaMode::Opaque),
                            ("MASK", AlphaMode::Mask),
                            ("BLEND", AlphaMode::Blend),
                        ],
                        ctx,
                    )
                },
            )?,
            alpha_cutoff: self
                .field(id, SourceMember::AlphaCutoff, ctx)?
                .map(|id| self.float(id, ctx))
                .transpose()?,
            double_sided: self.boolean_or(id, SourceMember::DoubleSided, false, ctx)?,
            normal_texture: self
                .field(id, SourceMember::NormalTexture, ctx)?
                .map(|id| self.texture_info(id, Some(SourceMember::Scale), ctx))
                .transpose()?,
            occlusion_texture: self
                .field(id, SourceMember::OcclusionTexture, ctx)?
                .map(|id| self.texture_info(id, Some(SourceMember::Strength), ctx))
                .transpose()?,
            emissive_texture: self
                .field(id, SourceMember::EmissiveTexture, ctx)?
                .map(|id| self.texture_info(id, None, ctx))
                .transpose()?,
            unlit: self
                .field(id, SourceMember::Extensions, ctx)?
                .map(|id| self.field(id, SourceMember::KhrMaterialsUnlit, ctx))
                .transpose()?
                .flatten(),
            emissive_strength: self
                .field(id, SourceMember::Extensions, ctx)?
                .map(|id| self.field(id, SourceMember::KhrMaterialsEmissiveStrength, ctx))
                .transpose()?
                .flatten(),
            clearcoat: self
                .field(id, SourceMember::Extensions, ctx)?
                .map(|id| self.field(id, SourceMember::KhrMaterialsClearcoat, ctx))
                .transpose()?
                .flatten(),
            sheen: self
                .field(id, SourceMember::Extensions, ctx)?
                .map(|id| self.field(id, SourceMember::KhrMaterialsSheen, ctx))
                .transpose()?
                .flatten(),
        })
    }

    fn camera<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Camera<'scope>> {
        let orthographic = self
            .field(id, SourceMember::Orthographic, ctx)?
            .map(|data| -> ParseResult<_> {
                Ok(Projection::Orthographic {
                    xmag: self.float(self.required(data, SourceMember::Xmag, ctx)?, ctx)?,
                    ymag: self.float(self.required(data, SourceMember::Ymag, ctx)?, ctx)?,
                    znear: self.float(self.required(data, SourceMember::Znear, ctx)?, ctx)?,
                    zfar: self.float(self.required(data, SourceMember::Zfar, ctx)?, ctx)?,
                })
            })
            .transpose()?;
        let perspective = self
            .field(id, SourceMember::Perspective, ctx)?
            .map(|data| -> ParseResult<_> {
                Ok(Projection::Perspective {
                    yfov: self.float(self.required(data, SourceMember::Yfov, ctx)?, ctx)?,
                    znear: self.float(self.required(data, SourceMember::Znear, ctx)?, ctx)?,
                    aspect_ratio: self
                        .field(data, SourceMember::AspectRatio, ctx)?
                        .map(|id| self.float(id, ctx))
                        .transpose()?,
                    zfar: self
                        .field(data, SourceMember::Zfar, ctx)?
                        .map(|id| self.float(id, ctx))
                        .transpose()?,
                })
            })
            .transpose()?;
        let kind = self.text(self.required(id, SourceMember::Type, ctx)?, ctx)?;
        let projection = match kind.as_str() {
            "orthographic" => orthographic,
            "perspective" => perspective,
            _ => return Err(self.invalid("glTF camera type is invalid", ctx)),
        }
        .ok_or_else(|| {
            self.invalid(
                "glTF camera discriminator requires its matching projection object",
                ctx,
            )
        })?;
        Ok(Camera {
            source_value: id,
            name: self.name(id, ctx)?,
            projection,
        })
    }

    pub(super) fn emissive_strength<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<f32> {
        self.object(id, ctx)?;
        let Some(id) = self.field(id, SourceMember::EmissiveStrength, ctx)? else {
            return Ok(1.0);
        };
        let value = self.number(id, ctx)?;
        if value < 0.0 {
            return Err(self.invalid("glTF emissiveStrength must be nonnegative", ctx));
        }
        let narrowed = value as f32;
        if !narrowed.is_finite() || (value != 0.0 && narrowed == 0.0) {
            return Err(self.invalid(
                "glTF emissiveStrength exceeds the canonical F32 domain",
                ctx,
            ));
        }
        // A nonzero JSON mantissa may already have underflowed while parsing f64.
        if value == 0.0 {
            let text = self.raw_str(id, ctx)?;

            let underflows = {
                ctx.charge_batch([(ImportWorkClass::WorkUnits, text.len() as u64)])?;
                {
                    text.bytes()
                        .take_while(|&byte| !matches!(byte, b'e' | b'E'))
                        .any(|byte| matches!(byte, b'1'..=b'9'))
                }
            };
            if underflows {
                return Err(self.invalid(
                    "glTF emissiveStrength underflows the canonical F32 domain",
                    ctx,
                ));
            }
        }
        Ok(narrowed)
    }

    fn material_extension_float<'session: 'scope>(
        &self,
        id: ValueId,
        unit: bool,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<f32> {
        let value = self.number(id, ctx)?;
        if unit && !(0.0..=1.0).contains(&value) {
            return Err(self.invalid("glTF material extension factor must be in [0,1]", ctx));
        }
        let narrowed = value as f32;
        if !narrowed.is_finite() || (value != 0.0 && narrowed == 0.0) {
            return Err(self.invalid(
                "glTF material extension number exceeds the canonical F32 domain",
                ctx,
            ));
        }
        if value == 0.0 {
            let token = self.value(id);
            let mut mantissa = true;

            for chunk in
                self.bytes[token.start..token.end].chunks(crate::parser::BYTE_POLL_INTERVAL)
            {
                {
                    for &byte in chunk {
                        let underflows = {
                            ctx.charge_batch([(ImportWorkClass::WorkUnits, 1)])?;
                            {
                                if matches!(byte, b'e' | b'E') {
                                    mantissa = false;
                                }

                                mantissa && matches!(byte, b'1'..=b'9')
                            }
                        };
                        if underflows {
                            return Err(ctx.format_failure(GltfFailure::invalid_document(
                                "glTF material extension number underflows the canonical F32 domain",
                            )));
                        }
                    }
                };
            }
        }
        Ok(narrowed)
    }

    fn material_unit_or<'session: 'scope>(
        &self,
        object: ValueId,
        key: SourceMember,
        default: f32,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<f32> {
        self.field(object, key, ctx)?.map_or(Ok(default), |id| {
            self.material_extension_float(id, true, ctx)
        })
    }

    fn material_extension_texture<'session: 'scope>(
        &self,
        object: ValueId,
        key: SourceMember,
        normal: bool,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Option<texture::Info>> {
        self.field(object, key, ctx)?
            .map(|id| {
                let mut info = self.texture_info(id, None, ctx)?;
                if normal {
                    info.strength = self
                        .field(id, SourceMember::Scale, ctx)?
                        .map_or(Ok(1.0), |id| self.material_extension_float(id, false, ctx))?;
                }
                Ok(info)
            })
            .transpose()
    }

    pub(super) fn clearcoat<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Clearcoat> {
        self.object(id, ctx)?;
        Ok(Clearcoat {
            factor: self.material_unit_or(id, SourceMember::ClearcoatFactor, 0.0, ctx)?,
            roughness: self.material_unit_or(
                id,
                SourceMember::ClearcoatRoughnessFactor,
                0.0,
                ctx,
            )?,
            texture: self.material_extension_texture(
                id,
                SourceMember::ClearcoatTexture,
                false,
                ctx,
            )?,
            roughness_texture: self.material_extension_texture(
                id,
                SourceMember::ClearcoatRoughnessTexture,
                false,
                ctx,
            )?,
            normal_texture: self.material_extension_texture(
                id,
                SourceMember::ClearcoatNormalTexture,
                true,
                ctx,
            )?,
        })
    }

    pub(super) fn sheen<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Sheen> {
        self.object(id, ctx)?;
        let mut color = [0.0; 3];
        if let Some(id) = self.field(id, SourceMember::SheenColorFactor, ctx)? {
            self.kind(
                id,
                ValueKind::Array,
                "glTF sheenColorFactor requires an array",
                ctx,
            )?;
            if self.value(id).child_count != 3 {
                return Err(self.invalid("glTF sheenColorFactor requires three components", ctx));
            }
            for (lane, id) in color.iter_mut().zip(self.children(id)) {
                *lane = self.material_extension_float(id, true, ctx)?;
            }
        }
        Ok(Sheen {
            color,
            roughness: self.material_unit_or(id, SourceMember::SheenRoughnessFactor, 0.0, ctx)?,
            color_texture: self.material_extension_texture(
                id,
                SourceMember::SheenColorTexture,
                false,
                ctx,
            )?,
            roughness_texture: self.material_extension_texture(
                id,
                SourceMember::SheenRoughnessTexture,
                false,
                ctx,
            )?,
        })
    }

    pub(super) fn transform<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<extensions::texture::TextureTransform> {
        self.object(id, ctx)?;
        Ok(extensions::texture::TextureTransform {
            offset: self.fixed_default(id, SourceMember::Offset, [0.; 2], ctx)?,
            rotation: self.float_or(id, SourceMember::Rotation, 0., ctx)?,
            scale: self.fixed_default(id, SourceMember::Scale, [1.; 2], ctx)?,
            tex_coord: self
                .optional_id(id, SourceMember::TexCoord, ctx)?
                .map(|id| id.0),
        })
    }

    pub(super) fn punctual_light_reference<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Index> {
        self.required_id(id, SourceMember::Light, ctx)
    }

    fn light_number<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<f64> {
        let value = self.number(id, ctx)?;
        if value == 0.0 {
            let text = self.raw_str(id, ctx)?;

            // Source signs and nonzero values must not disappear during binary64 parsing.
            let underflows = {
                ctx.charge_batch([(ImportWorkClass::WorkUnits, text.len() as u64)])?;
                {
                    text.bytes()
                        .take_while(|&byte| !matches!(byte, b'e' | b'E'))
                        .any(|byte| matches!(byte, b'1'..=b'9'))
                }
            };
            if underflows {
                return Err(self.invalid(
                    "glTF light number underflows the binary64 source domain",
                    ctx,
                ));
            }
        }
        Ok(value)
    }

    pub(super) fn light<'session: 'scope>(
        &self,
        id: ValueId,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Light<'scope>> {
        self.object(id, ctx)?;
        let mut color = [1.0; 3];
        if let Some(id) = self.field(id, SourceMember::Color, ctx)? {
            self.kind(
                id,
                ValueKind::Array,
                "glTF light color requires an array",
                ctx,
            )?;
            if self.value(id).child_count != 3 {
                return Err(self.invalid("glTF light color requires three components", ctx));
            }
            for (component, id) in color.iter_mut().zip(self.children(id)) {
                *component = self.light_number(id, ctx)?;
            }
        }
        let spot = self
            .field(id, SourceMember::Spot, ctx)?
            .map(|id| -> ParseResult<LightSpot> {
                self.object(id, ctx)?;
                Ok(LightSpot {
                    inner_cone_angle: self
                        .field(id, SourceMember::InnerConeAngle, ctx)?
                        .map_or(Ok(0.0), |id| self.light_number(id, ctx))?,
                    outer_cone_angle: self
                        .field(id, SourceMember::OuterConeAngle, ctx)?
                        .map_or(Ok(std::f64::consts::FRAC_PI_4), |id| {
                            self.light_number(id, ctx)
                        })?,
                })
            })
            .transpose()?;
        Ok(Light {
            name: self
                .field(id, SourceMember::Name, ctx)?
                .map(|id| self.text(id, ctx))
                .transpose()?,
            kind: self.text(self.required(id, SourceMember::Type, ctx)?, ctx)?,
            color,
            intensity: self
                .field(id, SourceMember::Intensity, ctx)?
                .map_or(Ok(1.0), |id| self.light_number(id, ctx))?,
            range: self
                .field(id, SourceMember::Range, ctx)?
                .map(|id| self.light_number(id, ctx))
                .transpose()?,
            spot,
        })
    }

    fn lights<'session: 'scope>(
        &self,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<List<'scope, ValueId>> {
        let payload = self
            .field(0, SourceMember::Extensions, ctx)?
            .map(|id| self.field(id, SourceMember::KhrLightsPunctual, ctx))
            .transpose()?
            .flatten();
        let lights = payload
            .map(|id| self.required(id, SourceMember::Lights, ctx))
            .transpose()?;
        if lights.is_some_and(|id| {
            self.value(id).kind == ValueKind::Array && self.value(id).child_count == 0
        }) {
            return Err(self.invalid("glTF punctual lights requires a nonempty lights array", ctx));
        }
        self.list(
            lights,
            |id, ctx| {
                self.object(id, ctx)?;
                Ok(id)
            },
            ctx,
        )
    }

    pub(super) fn root<'session: 'scope>(
        &self,
        ctx: &mut ParseContext<'session, '_>,
    ) -> ParseResult<Tables<'scope>> {
        self.object(0, ctx)?;
        self.version(ctx)?;
        Ok(Tables {
            scene: self.optional_id(0, SourceMember::Scene, ctx)?,
            scenes: self.list(
                self.field(0, SourceMember::Scenes, ctx)?,
                |id, ctx| {
                    let _name = self.name(id, ctx)?;
                    Ok(Scene {
                        source_value: id,
                        nodes: self.list(
                            self.field(id, SourceMember::Nodes, ctx)?,
                            |id, ctx| self.id(id, ctx),
                            ctx,
                        )?,
                    })
                },
                ctx,
            )?,
            nodes: self.list(
                self.field(0, SourceMember::Nodes, ctx)?,
                |id, ctx| {
                    let matrix_id = self.field(id, SourceMember::Matrix, ctx)?;
                    if matrix_id.is_some() {
                        for property in [
                            SourceMember::Translation,
                            SourceMember::Rotation,
                            SourceMember::Scale,
                        ] {
                            if self.field(id, property, ctx)?.is_some() {
                                return Err(self.invalid(
                                    "glTF node matrix and TRS properties are mutually exclusive",
                                    ctx,
                                ));
                            }
                        }
                    }
                    let matrix: Option<[f32; 16]> =
                        matrix_id.map(|id| self.fixed(id, ctx)).transpose()?;
                    if let Some(cells) = matrix.as_ref() {
                        let columns = std::array::from_fn(|column| {
                            std::array::from_fn(|row| cells[column * 4 + row])
                        });

                        {
                            ctx.charge_batch([(ImportWorkClass::WorkUnits, 22)])?;
                            super::transforms::node_matrix(&columns)
                        }
                        .map_err(|reason| self.invalid(reason, ctx))?;
                    }
                    Ok(Node {
                        source_value: id,
                        name: self.name(id, ctx)?,
                        children: self.list(
                            self.field(id, SourceMember::Children, ctx)?,
                            |id, ctx| self.id(id, ctx),
                            ctx,
                        )?,
                        mesh: self.optional_id(id, SourceMember::Mesh, ctx)?,
                        skin: self.optional_id(id, SourceMember::Skin, ctx)?,
                        camera: self.optional_id(id, SourceMember::Camera, ctx)?,
                        punctual_light: self
                            .field(id, SourceMember::Extensions, ctx)?
                            .map(|id| self.field(id, SourceMember::KhrLightsPunctual, ctx))
                            .transpose()?
                            .flatten(),
                        matrix,
                        translation: self.fixed_default(
                            id,
                            SourceMember::Translation,
                            [0.; 3],
                            ctx,
                        )?,
                        rotation: self.fixed_default(
                            id,
                            SourceMember::Rotation,
                            [0., 0., 0., 1.],
                            ctx,
                        )?,
                        scale: self.fixed_default(id, SourceMember::Scale, [1.; 3], ctx)?,
                        weights: self.weights(id, ctx)?,
                    })
                },
                ctx,
            )?,
            meshes: self.list(
                self.field(0, SourceMember::Meshes, ctx)?,
                |id, ctx| {
                    Ok(mesh::Mesh {
                        source_value: id,
                        name: self.name(id, ctx)?,
                        primitives: self.list(
                            Some(self.required(id, SourceMember::Primitives, ctx)?),
                            |id, ctx| self.primitive(id, ctx),
                            ctx,
                        )?,
                        weights: self.weights(id, ctx)?,
                    })
                },
                ctx,
            )?,
            accessors: self.list(
                self.field(0, SourceMember::Accessors, ctx)?,
                |id, ctx| self.accessor(id, ctx),
                ctx,
            )?,
            buffers: self.list(
                self.field(0, SourceMember::Buffers, ctx)?,
                |id, ctx| {
                    let [name, uri, length] = self.fields(
                        id,
                        [
                            SourceMember::Name,
                            SourceMember::Uri,
                            SourceMember::ByteLength,
                        ],
                        ctx,
                    )?;
                    let _name = name.map(|id| self.text(id, ctx)).transpose()?;
                    Ok(Buffer {
                        source_value: id,
                        uri: uri.map(|id| self.text(id, ctx)).transpose()?,
                        byte_length: length.map_or(Ok(0), |id| self.size(id, ctx))?,
                    })
                },
                ctx,
            )?,
            buffer_views: self.list(
                self.field(0, SourceMember::BufferViews, ctx)?,
                |id, ctx| {
                    let [name, stride, buffer, length, offset, target] = self.fields(
                        id,
                        [
                            SourceMember::Name,
                            SourceMember::ByteStride,
                            SourceMember::Buffer,
                            SourceMember::ByteLength,
                            SourceMember::ByteOffset,
                            SourceMember::Target,
                        ],
                        ctx,
                    )?;
                    let _name = name.map(|id| self.text(id, ctx)).transpose()?;
                    let stride = stride.map(|id| self.size(id, ctx)).transpose()?;
                    if stride.is_some_and(|size| !(4..=252).contains(&size)) {
                        return Err(self.invalid("glTF byteStride must be in 4..=252", ctx));
                    }
                    Ok(buffer::View {
                        source_value: id,
                        buffer: self
                            .id(self.required_value(buffer, SourceMember::Buffer, ctx)?, ctx)?,
                        byte_length: self.size(
                            self.required_value(length, SourceMember::ByteLength, ctx)?,
                            ctx,
                        )?,
                        byte_offset: offset.map(|id| self.size(id, ctx)).transpose()?,
                        byte_stride: stride.map(|size| size as usize),
                        target: target
                            .map(|id| self.enum_uint(id, &[(34962, 34962), (34963, 34963)], ctx))
                            .transpose()?,
                    })
                },
                ctx,
            )?,
            skins: self.list(
                self.field(0, SourceMember::Skins, ctx)?,
                |id, ctx| {
                    Ok(Skin {
                        source_value: id,
                        name: self.name(id, ctx)?,
                        joints: self.list(
                            Some(self.required(id, SourceMember::Joints, ctx)?),
                            |id, ctx| self.id(id, ctx),
                            ctx,
                        )?,
                        skeleton: self.optional_id(id, SourceMember::Skeleton, ctx)?,
                        inverse_bind_matrices: self.optional_id(
                            id,
                            SourceMember::InverseBindMatrices,
                            ctx,
                        )?,
                    })
                },
                ctx,
            )?,
            images: self.list(
                self.field(0, SourceMember::Images, ctx)?,
                |id, ctx| {
                    Ok(Image {
                        source_value: id,
                        name: self.name(id, ctx)?,
                        uri: self
                            .field(id, SourceMember::Uri, ctx)?
                            .map(|id| self.text(id, ctx))
                            .transpose()?,
                        mime_type: self
                            .field(id, SourceMember::MimeType, ctx)?
                            .map(|id| self.text(id, ctx))
                            .transpose()?,
                        buffer_view: self.optional_id(id, SourceMember::BufferView, ctx)?,
                    })
                },
                ctx,
            )?,
            textures: self.list(
                self.field(0, SourceMember::Textures, ctx)?,
                |id, ctx| {
                    Ok(Texture {
                        source_value: id,
                        name: self.name(id, ctx)?,
                        source: self.required_id(id, SourceMember::Source, ctx)?,
                        sampler: self.optional_id(id, SourceMember::Sampler, ctx)?,
                    })
                },
                ctx,
            )?,
            samplers: self.list(
                self.field(0, SourceMember::Samplers, ctx)?,
                |id, ctx| {
                    Ok(Sampler {
                        source_value: id,
                        name: self.name(id, ctx)?,
                        mag_filter: self
                            .field(id, SourceMember::MagFilter, ctx)?
                            .map(|id| {
                                self.enum_uint(
                                    id,
                                    &[(9728, MagFilter::Nearest), (9729, MagFilter::Linear)],
                                    ctx,
                                )
                            })
                            .transpose()?,
                        min_filter: self
                            .field(id, SourceMember::MinFilter, ctx)?
                            .map(|id| {
                                self.enum_uint(
                                    id,
                                    &[
                                        (9728, MinFilter::Nearest),
                                        (9729, MinFilter::Linear),
                                        (9984, MinFilter::NearestMipmapNearest),
                                        (9985, MinFilter::LinearMipmapNearest),
                                        (9986, MinFilter::NearestMipmapLinear),
                                        (9987, MinFilter::LinearMipmapLinear),
                                    ],
                                    ctx,
                                )
                            })
                            .transpose()?,
                        wrap_s: self.field(id, SourceMember::WrapS, ctx)?.map_or(
                            Ok(WrappingMode::Repeat),
                            |id| {
                                self.enum_uint(
                                    id,
                                    &[
                                        (33071, WrappingMode::ClampToEdge),
                                        (33648, WrappingMode::MirroredRepeat),
                                        (10497, WrappingMode::Repeat),
                                    ],
                                    ctx,
                                )
                            },
                        )?,
                        wrap_t: self.field(id, SourceMember::WrapT, ctx)?.map_or(
                            Ok(WrappingMode::Repeat),
                            |id| {
                                self.enum_uint(
                                    id,
                                    &[
                                        (33071, WrappingMode::ClampToEdge),
                                        (33648, WrappingMode::MirroredRepeat),
                                        (10497, WrappingMode::Repeat),
                                    ],
                                    ctx,
                                )
                            },
                        )?,
                    })
                },
                ctx,
            )?,
            materials: self.list(
                self.field(0, SourceMember::Materials, ctx)?,
                |id, ctx| self.material(id, ctx),
                ctx,
            )?,
            cameras: self.list(
                self.field(0, SourceMember::Cameras, ctx)?,
                |id, ctx| self.camera(id, ctx),
                ctx,
            )?,
            lights: self.lights(ctx)?,
            animations: self.list(
                self.field(0, SourceMember::Animations, ctx)?,
                |id, ctx| {
                    Ok(animation::Animation {
                        source_value: id,
                        name: self.name(id, ctx)?,
                        channels: self.list(
                            Some(self.required(id, SourceMember::Channels, ctx)?),
                            |id, ctx| {
                                let target = self.required(id, SourceMember::Target, ctx)?;
                                Ok(animation::Channel {
                                    source_value: id,
                                    sampler: self.required_id(id, SourceMember::Sampler, ctx)?,
                                    target: animation::Target {
                                        node: self
                                            .field(target, SourceMember::Node, ctx)?
                                            .map(|id| self.id(id, ctx))
                                            .transpose()?,
                                        path: self.enum_text(
                                            self.required(target, SourceMember::Path, ctx)?,
                                            &[
                                                ("translation", animation::Property::Translation),
                                                ("rotation", animation::Property::Rotation),
                                                ("scale", animation::Property::Scale),
                                                (
                                                    "weights",
                                                    animation::Property::MorphTargetWeights,
                                                ),
                                            ],
                                            ctx,
                                        )?,
                                    },
                                })
                            },
                            ctx,
                        )?,
                        samplers: self.list(
                            Some(self.required(id, SourceMember::Samplers, ctx)?),
                            |id, ctx| {
                                Ok(animation::Sampler {
                                    source_value: id,
                                    input: self.required_id(id, SourceMember::Input, ctx)?,
                                    output: self.required_id(id, SourceMember::Output, ctx)?,
                                    interpolation: self
                                        .field(id, SourceMember::Interpolation, ctx)?
                                        .map_or(Ok(animation::Interpolation::Linear), |id| {
                                            self.enum_text(
                                                id,
                                                &[
                                                    ("LINEAR", animation::Interpolation::Linear),
                                                    ("STEP", animation::Interpolation::Step),
                                                    (
                                                        "CUBICSPLINE",
                                                        animation::Interpolation::CubicSpline,
                                                    ),
                                                ],
                                                ctx,
                                            )
                                        })?,
                                })
                            },
                            ctx,
                        )?,
                    })
                },
                ctx,
            )?,
            extensions_used: self.list(
                self.field(0, SourceMember::ExtensionsUsed, ctx)?,
                |id, ctx| self.text(id, ctx),
                ctx,
            )?,
            extensions_required: self.list(
                self.field(0, SourceMember::ExtensionsRequired, ctx)?,
                |id, ctx| self.text(id, ctx),
                ctx,
            )?,
        })
    }

    fn version<'session: 'scope>(&self, ctx: &mut ParseContext<'session, '_>) -> ParseResult<()> {
        let asset = self.required(0, SourceMember::Asset, ctx)?;
        self.object(asset, ctx)?;
        let version_id = self.required(asset, SourceMember::Version, ctx)?;
        self.kind(
            version_id,
            ValueKind::String,
            "asset.version is required and must be a string",
            ctx,
        )?;
        let version_text = self.text(version_id, ctx)?;
        let version = parse_version(version_text.as_str()).ok_or_else(|| {
            self.invalid(
                "asset.version must be two decimal components without leading zeros",
                ctx,
            )
        })?;
        let minimum_text = self
            .field(asset, SourceMember::MinVersion, ctx)?
            .map(|id| {
                self.kind(
                    id,
                    ValueKind::String,
                    "asset.minVersion must be a string",
                    ctx,
                )?;
                self.text(id, ctx)
            })
            .transpose()?;
        let minimum = minimum_text
            .as_ref()
            .map(|text| {
                parse_version(text.as_str()).ok_or_else(|| {
                    self.invalid(
                        "asset.minVersion must be two decimal components without leading zeros",
                        ctx,
                    )
                })
            })
            .transpose()?;
        if minimum.is_some_and(|minimum| minimum > version) {
            return Err(self.invalid("asset.minVersion must not exceed asset.version", ctx));
        }
        if version.0 != 2 {
            return Err(ctx.format_failure(GltfFailure::unsupported(
                "asset.version",
                "asset.version major version is outside the glTF 2.x profile",
            )));
        }
        if minimum.is_some_and(|minimum| minimum != (2, 0)) {
            return Err(ctx.format_failure(GltfFailure::unsupported(
                "asset.minVersion",
                "asset.minVersion requires an unsupported glTF version; supported: 2.0",
            )));
        }
        for field in [SourceMember::Generator, SourceMember::Copyright] {
            if let Some(id) = self.field(asset, field, ctx)? {
                self.kind(
                    id,
                    ValueKind::String,
                    "glTF asset descriptive field requires a string",
                    ctx,
                )?;
            }
        }
        Ok(())
    }
}

fn parse_version(value: &str) -> Option<(u32, u32)> {
    fn component(value: &str) -> Option<u32> {
        if value.is_empty() || value.len() > 9 || (value.len() > 1 && value.starts_with('0')) {
            return None;
        }
        value.bytes().try_fold(0u32, |value, byte| {
            byte.is_ascii_digit()
                .then(|| value * 10 + u32::from(byte - b'0'))
        })
    }
    let (major, minor) = value.split_once('.')?;
    Some((component(major)?, component(minor)?))
}
