use crate::recipe::FaceFeatureOp;

use super::*;

impl TextSourceMap {
    pub(in crate::recipe::text) fn face_error_span(
        &self,
        recipe: &Recipe,
        path: &[PathSegment],
        error: &ModelError,
    ) -> Option<TextSpan> {
        let [PathSegment::Key(collection), PathSegment::Key(name)] = path else {
            return None;
        };
        if collection != "defs" {
            return None;
        }
        let definition = self.node_at(path)?;
        let child = |node: &SourceNode, key| node.keys.get(key).map(|&id| &self.nodes[id]);
        let operation = child(definition, "operation");
        let frame = match recipe.defs.get(name)? {
            NodeDef::FaceFeature {
                operation: FaceFeatureOp::InFrame { .. },
                ..
            } if face_failure(error, true) => {
                child(definition, "frame").or_else(|| child(operation?, "frame"))
            }
            NodeDef::ProjectDecal { frame: Some(_), .. } if face_failure(error, false) => {
                child(definition, "on").or_else(|| child(definition, "frame"))
            }
            NodeDef::FaceFeature {
                operation: FaceFeatureOp::DefineSockets { sockets },
                ..
            } if sockets.len() == 1 && face_failure(error, true) => {
                let frames =
                    child(definition, "sockets").or_else(|| child(operation?, "sockets"))?;
                child(frames, sockets.keys().next()?.as_str())
            }
            _ => None,
        }?;
        frame.face_span
    }
}

fn face_failure(error: &ModelError, only_frame_selects_faces: bool) -> bool {
    // In-frame features use the constructor's selector. Workplane failures also
    // carry specific messages from the shared face-plane computation.
    (only_frame_selects_faces && error.kind == ModelErrorKind::SelectorMismatch)
        || error.kind == ModelErrorKind::InvalidRecipe
            && [
                "face_frame ",
                "face_feature requires coplanar faces",
                "face_feature selected face ",
                "face_feature up ",
            ]
            .iter()
            .any(|prefix| error.message.starts_with(prefix))
}
