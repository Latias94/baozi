use super::*;
use crate::recipe::text::sugar::{frame_kind, node_layouts};
use crate::recipe::text::types::FrameValue;

impl Lowerer<'_, '_> {
    pub(in crate::recipe::text::lower) fn eval_frame(
        &mut self,
        head: Token,
        args: &[Value],
        base: Option<FrameValue>,
        span: TextSpan,
    ) -> Result<Typed, TextError> {
        let name = head.text(self.source);
        let kind = frame_kind(name).expect("frame constructor dispatch");
        if base.is_some() && kind != "transform" {
            return Err(TextError::coded(
                "bzi.pipe_stage",
                span,
                "a frame pipe requires translate_frame or rotate_frame",
            ));
        }
        let (bytes, id) = self.temporary_value(span)?;
        let mut frame = Map::new();
        self.json_bytes.add(2)?;
        self.generated_field(&mut frame, id, "kind", kind, head.span)?;
        let mut face_span = (kind == "face").then_some(span);
        let pipe_key = if let Some(base) = base {
            face_span = base.face_span;
            self.generated_argument(&mut frame, id, "base", base.json, span)?;
            Some("base")
        } else {
            None
        };
        let call = node_layouts(name).expect("frame constructor layout");
        self.call_fields(&mut frame, head, args, id, call, pipe_key)?;
        if kind == "transform" && pipe_key.is_none() {
            face_span = self.map.child_face_span(id, "base");
        }
        self.json_bytes.len = bytes;
        let value = Json::Object(frame);
        // Repeated expansion can compose frames without nesting the source syntax.
        super::super::super::check_lowered_depth(&value, 0)?;
        Ok(Typed {
            ty: Ty::Frame,
            value: Val::Frame(FrameValue {
                json: value,
                face_span,
            }),
        })
    }

    pub(super) fn eval_path(
        &mut self,
        head: Token,
        args: &[Value],
        span: TextSpan,
    ) -> Result<Typed, TextError> {
        let (bytes, id) = self.temporary_value(span)?;
        let value = self.value_call(head, args, Rule::Record(Record::Path), id)?;
        self.json_bytes.len = bytes;
        Ok(Typed {
            ty: Ty::Path,
            value: Val::Path(value),
        })
    }

    fn temporary_value(&mut self, span: TextSpan) -> Result<(usize, usize), TextError> {
        let key = self.counted_name(format_args!("__value_{}", span.start), span)?;
        let id = self.map.key(0, &key, self.ledger)?;
        self.origin(id, span, None)?;
        Ok((self.json_bytes.len, id))
    }
}
