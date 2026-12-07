use serde_json::{Number, Value};

use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::recipe::params::{NodeFields, Shape};
use crate::recipe::text::push;

pub(in crate::recipe) fn remap_material_slot(number: &mut Number, slots: &[u32]) {
    if let Some(slot) = number.as_u64().and_then(|slot| usize::try_from(slot).ok())
        && slot != 0
        && let Some(&mapped) = slots.get(slot)
    {
        *number = Number::from(mapped);
    }
}

// Preserve the lowered JSON view's literal indices in the final palette.
// Scalar marker objects are left for resolution, where their indices are mapped once.
pub(in crate::recipe::text) fn remap_literal_material_slots(
    value: &mut Value,
    shape: Shape,
    slots: &[u32],
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<(), ModelError> {
    let mut stack = Vec::new();
    let result = (|| {
        push(&mut stack, (value, shape), ledger)?;
        while let Some((value, shape)) = stack.pop() {
            control.check()?;
            ledger.charge_work(1)?;
            match (value, shape) {
                (Value::Object(object), Shape::Node) => {
                    let fields = NodeFields::new(
                        object.get("op").and_then(Value::as_str).unwrap_or_default(),
                    );
                    for (key, item) in object {
                        push(&mut stack, (item, fields.field(key)), ledger)?;
                    }
                }
                (
                    Value::Object(object),
                    Shape::Record(_) | Shape::Map(_) | Shape::Selector | Shape::Assertion,
                ) => {
                    if matches!(shape, Shape::Selector)
                        && let Some(Value::Number(number)) = object.get_mut("material")
                    {
                        remap_material_slot(number, slots);
                    }
                    let variant = shape.joint_variant(object);
                    for (key, item) in object {
                        push(&mut stack, (item, shape.field(key, variant)), ledger)?;
                    }
                }
                (Value::Array(items), Shape::Array(child)) => {
                    for item in items {
                        push(&mut stack, (item, *child), ledger)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    })();
    let bytes = product(stack.capacity(), size_of::<(&mut Value, Shape)>())?;
    drop(stack);
    ledger.release_memory(bytes);
    result
}
