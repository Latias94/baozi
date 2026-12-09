#[derive(Default)]
pub(super) struct Layer {
    pub(super) metadata: Vec<Field>,
    pub(super) prims: Vec<Prim>,
}

pub(super) struct Prim {
    pub(super) parent: Option<usize>,
    pub(super) name: String,
    pub(super) schema: &'static str,
    pub(super) metadata: Vec<Field>,
    pub(super) properties: Vec<Property>,
}

pub(super) struct Field {
    pub(super) name: &'static str,
    pub(super) value: Value,
}

pub(super) struct Property {
    pub(super) name: String,
    pub(super) custom: bool,
    pub(super) metadata: Vec<Field>,
    pub(super) value: PropertyValue,
}

pub(super) enum PropertyValue {
    Attribute {
        type_name: &'static str,
        uniform: bool,
        default: Option<Value>,
        samples: Vec<(f64, Value)>,
        connection: Option<String>,
    },
    Relationship(Vec<String>),
}

pub(super) enum Value {
    Bool(bool),
    Int(i32),
    Float(f32),
    // Retain the unrounded USDA literal for a schema attribute of type float.
    FloatWithPreciseLiteral(f64),
    Double(f64),
    String(String),
    Token(String),
    Asset(String),
    Vec2([f32; 2]),
    Vec3([f32; 3]),
    Vec3d([f64; 3]),
    Vec4([f32; 4]),
    Quat([f32; 4]),
    Quatd([f64; 4]),
    Matrix([f64; 16]),
    Ints(Vec<i32>),
    Floats(Vec<f32>),
    Tokens(Vec<String>),
    PrependedTokens(Vec<String>),
    Vec2s(Vec<[f32; 2]>),
    Vec3s(Vec<[f32; 3]>),
    Vec4s(Vec<[f32; 4]>),
    Quats(Vec<[f32; 4]>),
    Half3s(Vec<[u16; 3]>),
    Matrices(Vec<[f64; 16]>),
}

impl Layer {
    pub(super) fn add_prim(
        &mut self,
        parent: Option<usize>,
        name: impl Into<String>,
        schema: &'static str,
    ) -> usize {
        let index = self.prims.len();
        self.prims.push(Prim {
            parent,
            name: name.into(),
            schema,
            metadata: Vec::new(),
            properties: Vec::new(),
        });
        index
    }

    pub(super) fn path(&self, index: usize) -> String {
        let mut segments = Vec::new();
        let mut current = Some(index);
        while let Some(index) = current {
            let prim = &self.prims[index];
            segments.push(prim.name.as_str());
            current = prim.parent;
        }
        let mut path = String::new();
        for name in segments.into_iter().rev() {
            path.push('/');
            path.push_str(name);
        }
        path
    }

    pub(super) fn sanitize_labels(
        &mut self,
        ctx: &mut ExportContext<'_>,
    ) -> Result<(), ExportError> {
        fn string(value: &mut String, ctx: &mut ExportContext<'_>) -> Result<(), ExportError> {
            if value.contains('\0') {
                ctx.warn_loss(
                    "usd.label",
                    "OpenUSD labels cannot store embedded NUL characters",
                )?;
                *value = value.replace('\0', "\u{fffd}");
            }
            Ok(())
        }

        let metadata = self
            .metadata
            .iter_mut()
            .chain(self.prims.iter_mut().flat_map(|prim| {
                prim.metadata.iter_mut().chain(
                    prim.properties
                        .iter_mut()
                        .flat_map(|property| &mut property.metadata),
                )
            }));
        for field in metadata {
            ctx.check_cancelled()?;
            if let Value::String(label) = &mut field.value {
                string(label, ctx)?;
            }
        }
        for prim in self
            .prims
            .iter_mut()
            .filter(|prim| prim.schema == "Skeleton")
        {
            ctx.check_cancelled()?;
            for property in prim
                .properties
                .iter_mut()
                .filter(|property| property.name == "jointNames")
            {
                if let PropertyValue::Attribute {
                    default: Some(Value::Tokens(labels)),
                    ..
                } = &mut property.value
                {
                    for label in labels {
                        ctx.check_cancelled()?;
                        string(label, ctx)?;
                    }
                }
            }
        }
        Ok(())
    }
}

impl Field {
    pub(super) fn new(name: &'static str, value: Value) -> Self {
        Self { name, value }
    }
}

impl Prim {
    pub(super) fn custom_attribute(&mut self, name: &str, type_name: &'static str, value: Value) {
        self.attribute(name, type_name, value).custom = true;
    }

    pub(super) fn attribute(
        &mut self,
        name: impl Into<String>,
        type_name: &'static str,
        default: Value,
    ) -> &mut Property {
        self.property(
            name,
            PropertyValue::Attribute {
                type_name,
                uniform: false,
                default: Some(default),
                samples: Vec::new(),
                connection: None,
            },
        )
    }

    pub(super) fn relationship(
        &mut self,
        name: impl Into<String>,
        targets: Vec<String>,
    ) -> &mut Property {
        self.property(name, PropertyValue::Relationship(targets))
    }

    pub(super) fn uniform(
        &mut self,
        name: impl Into<String>,
        type_name: &'static str,
        default: Value,
    ) -> &mut Property {
        let property = self.attribute(name, type_name, default);
        if let PropertyValue::Attribute { uniform, .. } = &mut property.value {
            *uniform = true;
        }
        property
    }

    pub(super) fn display_name(&mut self, authored: Option<&str>) {
        if let Some(name) = authored.filter(|name| *name != self.name) {
            self.metadata
                .push(Field::new("displayName", Value::String(name.to_owned())));
        }
    }

    pub(super) fn apply_schema(&mut self, schema: &str) {
        if let Some(Value::PrependedTokens(schemas)) = self
            .metadata
            .iter_mut()
            .find(|field| field.name == "apiSchemas")
            .map(|field| &mut field.value)
        {
            if !schemas.iter().any(|known| known == schema) {
                schemas.push(schema.to_owned());
            }
        } else {
            self.metadata.push(Field::new(
                "apiSchemas",
                Value::PrependedTokens(vec![schema.to_owned()]),
            ));
        }
    }

    pub(super) fn sampled(
        &mut self,
        name: impl Into<String>,
        type_name: &'static str,
        default: Value,
        samples: Vec<(f64, Value)>,
    ) {
        if !samples.is_empty() {
            self.property(
                name,
                PropertyValue::Attribute {
                    type_name,
                    uniform: false,
                    default: Some(default),
                    samples,
                    connection: None,
                },
            );
        } else {
            self.attribute(name, type_name, default);
        }
    }

    pub(super) fn property(
        &mut self,
        name: impl Into<String>,
        value: PropertyValue,
    ) -> &mut Property {
        self.properties.push(Property {
            name: name.into(),
            custom: false,
            value,
            metadata: Vec::new(),
        });
        self.properties.last_mut().expect("property was inserted")
    }
}
use baozi_export::{ExportContext, ExportError};
