use super::Value;

macro_rules! arrays {
    ($($variant:ident => $kind:ident, $accessor:ident, $element:ty, |$item:ident| $row:expr);+ $(;)?) => {
        /// A borrowed array whose rows can be read without expanding packed storage.
        #[derive(Clone, Copy)]
        pub(crate) enum Array<'a, 'data> {
            Generic(&'a [Value<'data>]),
            $($kind(&'a [$element]),)+
        }

        impl<'data> Value<'data> {
            $(pub(crate) fn $accessor(&self) -> Option<&[$element]> {
                match self {
                    Self::$variant(values) => Some(values),
                    Self::Array(values) if values.is_empty() => Some(&[]),
                    _ => None,
                }
            })+

            pub(crate) fn array(&self) -> Option<Array<'_, 'data>> {
                match self {
                    Self::Array(values) => Some(Array::Generic(values)),
                    $(Self::$variant(_) => self.$accessor().map(Array::$kind),)+
                    _ => None,
                }
            }
        }

        impl<'a, 'data> Array<'a, 'data> {
            pub(crate) fn len(self) -> usize {
                match self {
                    Self::Generic(values) => values.len(),
                    $(Self::$kind(values) => values.len(),)+
                }
            }

            /// Reads a row at an index validated against this array's length.
            pub(crate) fn at(self, index: usize) -> Row<'a, 'data> {
                match self {
                    Self::Generic(values) => Row::Generic(&values[index]),
                    $(Self::$kind(values) => {
                        let $item = &values[index];
                        $row
                    },)+
                }
            }
        }
    };
}

arrays! {
    I32Array => I32, as_i32_slice, i32, |n| Row::Integer(i64::from(*n));
    I64Array => I64, as_i64_slice, i64, |n| Row::Integer(*n);
    F32Array => F32, as_f32_slice, f32, |n| Row::Float(f64::from(*n));
    F64Array => F64, as_f64_slice, f64, |n| Row::Float(*n);
    Vec2fArray => Vec2f, as_vec2f_slice, [f32; 2], |v| Row::VecF32(v);
    Vec3fArray => Vec3f, as_vec3f_slice, [f32; 3], |v| Row::VecF32(v);
    Vec4fArray => Vec4f, as_vec4f_slice, [f32; 4], |v| Row::VecF32(v);
    Vec3dArray => Vec3d, as_vec3d_slice, [f64; 3], |v| Row::VecF64(v);
    Mat4dArray => Mat4d, as_mat4d_slice, [f64; 16], |v| Row::Mat4d(v);
}

impl<'data> Value<'data> {
    pub(crate) fn rows(&self) -> Option<Array<'_, 'data>> {
        match self {
            Self::Tuple(values) => Some(Array::Generic(values)),
            _ => self.array(),
        }
    }

    pub(crate) fn is_empty_sequence(&self) -> bool {
        self.rows().is_some_and(Array::is_empty)
    }
}

impl Default for Array<'_, '_> {
    fn default() -> Self {
        Self::Generic(&[])
    }
}

impl<'a, 'data> Array<'a, 'data> {
    pub(crate) fn is_empty(self) -> bool {
        self.len() == 0
    }

    pub(crate) fn iter(self) -> impl ExactSizeIterator<Item = Row<'a, 'data>> {
        (0..self.len()).map(move |index| self.at(index))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Row<'a, 'data> {
    Generic(&'a Value<'data>),
    Integer(i64),
    Float(f64),
    VecF32(&'a [f32]),
    VecF64(&'a [f64]),
    Mat4d(&'a [f64; 16]),
}

impl<'a, 'data> From<&'a Value<'data>> for Row<'a, 'data> {
    fn from(value: &'a Value<'data>) -> Self {
        Self::Generic(value)
    }
}

impl<'a, 'data> Row<'a, 'data> {
    pub(crate) fn integer(self) -> Option<i64> {
        match self {
            Self::Generic(value) => value.integer(),
            Self::Integer(value) => Some(value),
            _ => None,
        }
    }

    pub(crate) fn number(self) -> Option<f64> {
        match self {
            Self::Generic(value) => value.number(),
            Self::Integer(value) => Some(value as f64),
            Self::Float(value) => Some(value),
            _ => None,
        }
    }

    pub(crate) fn text(self) -> Option<&'a str> {
        match self {
            Self::Generic(value) => value.text(),
            _ => None,
        }
    }

    pub(crate) fn components(self) -> Option<Array<'a, 'data>> {
        match self {
            Self::Generic(value) => value.rows(),
            Self::VecF32(values) => Some(Array::F32(values)),
            Self::VecF64(values) => Some(Array::F64(values)),
            _ => None,
        }
    }
}
