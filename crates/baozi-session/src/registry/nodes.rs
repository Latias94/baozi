use std::sync::LazyLock;

use baozi_model::recipe::metadata::{
    self, Discriminator, FieldDescriptor, FieldShape, RecordKind, VariantDescriptor,
};
use serde_json::json;

use super::{Field, Operation};
use schema::attach_definitions;

mod examples;
mod patch_value;
pub(super) mod projection;
pub(super) mod schema;
#[cfg(test)]
pub(super) mod tests;

pub use patch_value::parse_patch_value;

pub(crate) fn entries() -> Vec<Operation> {
    let definitions = projection::definitions();
    let node = metadata::record(RecordKind::Node);
    let Discriminator::Internal(tag) = node.discriminator else {
        unreachable!("node definitions are internally tagged");
    };
    metadata::node_ops()
        .iter()
        .map(|variant| {
            let name = variant.name;
            let (description, mut example) = examples::documentation(name);
            example[tag.name] = json!(name);
            let mut schema = projection::internal_variant(node, tag, variant);
            attach_definitions(&mut schema, &definitions);
            Operation {
                name,
                description,
                schema,
                fields: fields(variant),
                example,
            }
        })
        .collect()
}

fn fields(variant: &VariantDescriptor) -> Vec<Field> {
    let mut fields = Vec::new();
    for field in variant.fields {
        fields.push(project_field(field.name, field));
        if is_cleanup_steps(field) {
            fields.extend(
                CLEANUP_PATHS
                    .iter()
                    .map(|(path, descriptor)| project_field(path, descriptor)),
            );
        }
    }
    fields
}

fn project_field(path: &'static str, field: &FieldDescriptor) -> Field {
    let values = match field.slot.shape {
        FieldShape::Enum(values) => values,
        _ => &[],
    };
    Field {
        path,
        dimension: projection::public_dimension(field.slot.dimension),
        required: field.required,
        nullable: field.nullable,
        values,
    }
}

fn is_cleanup_steps(field: &FieldDescriptor) -> bool {
    matches!(
        field.slot.shape,
        FieldShape::Array(item) if item.shape == FieldShape::Record(RecordKind::Cleanup)
    )
}

static CLEANUP_PATHS: LazyLock<Vec<(String, &'static FieldDescriptor)>> = LazyLock::new(|| {
    let steps = metadata::node_ops()
        .iter()
        .flat_map(|variant| variant.fields)
        .find(|field| is_cleanup_steps(field))
        .expect("cleanup steps are part of the public field projection");
    let cleanup = metadata::record(RecordKind::Cleanup);
    let Discriminator::Internal(tag) = cleanup.discriminator else {
        unreachable!("cleanup steps are internally tagged");
    };
    std::iter::once(tag)
        .chain(cleanup.fields)
        .chain(cleanup.variants.iter().flat_map(|variant| variant.fields))
        .map(|field| (format!("{}.*.{}", steps.name, field.name), field))
        .collect()
});
