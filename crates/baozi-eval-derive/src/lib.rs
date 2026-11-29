#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Implements the `VertexLayout` derive re-exported by `baozi-eval`.

use std::collections::HashSet;

use proc_macro::TokenStream;
use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::{Span, TokenStream as Tokens};
use quote::{quote, quote_spanned};
use syn::{
    Data, DataStruct, DeriveInput, Error, Field, Fields, Ident, LitInt, Path, Result, Token,
    parenthesized,
    parse::{Parse, ParseStream},
    parse_macro_input,
    spanned::Spanned,
};

/// Generates a tightly packed vertex layout from a named `#[repr(C)]` struct.
///
/// Give each field one `#[baozi(...)]` semantic. The field type selects the encoding.
/// `uv`, `color`, `joints`, and `weights` accept a zero-based index such as
/// `#[baozi(uv(1))]` and default to index zero. Position and normal fields use `[f32; 3]`,
/// tangent fields use `[f32; 4]`, and UV fields use `[f32; 2]`. Colors and weights use
/// `[f32; 4]` or `[u8; 4]` (UNORM). Joints use `[u16; 4]` or `[u8; 4]`.
///
/// The derive provides `vertex_layout()`, `VERTEX_ATTRIBUTES`, `VERTEX_OFFSETS`, and
/// `VERTEX_STRIDE`. Offsets and stride are measured in bytes.
///
/// To override automatic crate discovery, use `#[baozi(crate = path::to::eval)]`
/// on the struct. The path must expose the evaluator's `pack` module.
#[proc_macro_derive(VertexLayout, attributes(baozi))]
pub fn derive_vertex_layout(input: TokenStream) -> TokenStream {
    expand(parse_macro_input!(input as DeriveInput))
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

fn expand(input: DeriveInput) -> Result<Tokens> {
    check_repr(&input)?;
    if !input.generics.params.is_empty() || input.generics.where_clause.is_some() {
        return Err(Error::new_spanned(
            &input.generics,
            "VertexLayout requires a struct without generics or a where clause",
        ));
    }
    let Data::Struct(DataStruct {
        fields: Fields::Named(fields),
        ..
    }) = &input.data
    else {
        return Err(Error::new(
            input.ident.span(),
            "VertexLayout requires a struct with named fields",
        ));
    };
    if fields.named.is_empty() {
        return Err(Error::new(
            fields.span(),
            "VertexLayout requires at least one field",
        ));
    }

    let pack = eval_pack_path(&input)?;
    let mut seen = HashSet::new();
    let mut attributes = Vec::with_capacity(fields.named.len());
    let helper = Ident::new("__BaoziVertexField", Span::mixed_site());
    for field in &fields.named {
        let Selection { semantic, set } = field_selection(field)?;
        if !seen.insert((semantic.clone(), set)) {
            return Err(Error::new(
                semantic.span(),
                "duplicate vertex semantic for this set",
            ));
        }
        let ty = &field.ty;
        attributes.push(quote_spanned! {ty.span()=>
            #helper::<#ty, #set>::#semantic
        });
    }

    let name = &input.ident;
    let count = fields.named.len();
    let fields_by_order = fields.named.iter().map(|field| &field.ident);
    Ok(quote! {
        #[automatically_derived]
        impl #name {
            /// Attribute specifications in field declaration order.
            pub const VERTEX_ATTRIBUTES: [#pack::VertexAttributeSpec; #count] = {
                struct #helper<T, const SET: ::core::primitive::u32>(::core::marker::PhantomData<T>);
                #[allow(dead_code)]
                impl<const SET: ::core::primitive::u32> #helper<[::core::primitive::f32; 2], SET> {
                    const UV: #pack::VertexAttributeSpec = #pack::VertexAttributeSpec::TexcoordF32(SET);
                }
                #[allow(dead_code)]
                impl<const SET: ::core::primitive::u32> #helper<[::core::primitive::f32; 3], SET> {
                    const POSITION: #pack::VertexAttributeSpec = #pack::VertexAttributeSpec::PositionF32;
                    const NORMAL: #pack::VertexAttributeSpec = #pack::VertexAttributeSpec::NormalF32;
                }
                #[allow(dead_code)]
                impl<const SET: ::core::primitive::u32> #helper<[::core::primitive::f32; 4], SET> {
                    const TANGENT: #pack::VertexAttributeSpec = #pack::VertexAttributeSpec::TangentF32;
                    const COLOR: #pack::VertexAttributeSpec = #pack::VertexAttributeSpec::ColorF32(SET);
                    const WEIGHTS: #pack::VertexAttributeSpec = #pack::VertexAttributeSpec::WeightsF32(SET);
                }
                #[allow(dead_code)]
                impl<const SET: ::core::primitive::u32> #helper<[::core::primitive::u8; 4], SET> {
                    const COLOR: #pack::VertexAttributeSpec = #pack::VertexAttributeSpec::ColorUnorm8(SET);
                    const JOINTS: #pack::VertexAttributeSpec = #pack::VertexAttributeSpec::JointsU8(SET);
                    const WEIGHTS: #pack::VertexAttributeSpec = #pack::VertexAttributeSpec::WeightsUnorm8(SET);
                }
                #[allow(dead_code)]
                impl<const SET: ::core::primitive::u32> #helper<[::core::primitive::u16; 4], SET> {
                    const JOINTS: #pack::VertexAttributeSpec = #pack::VertexAttributeSpec::JointsU16(SET);
                }
                [#(#attributes),*]
            };

            /// Field byte offsets in declaration order.
            pub const VERTEX_OFFSETS: [::core::primitive::usize; #count] = [
                #(::core::mem::offset_of!(Self, #fields_by_order)),*
            ];

            /// Byte stride of one record.
            pub const VERTEX_STRIDE: ::core::primitive::usize = ::core::mem::size_of::<Self>();

            /// Creates the layout consumed by the mesh packer.
            pub fn vertex_layout() -> #pack::VertexLayout {
                #pack::VertexLayout::new(Self::VERTEX_ATTRIBUTES)
            }
        }

        const _: () = {
            let mut end = 0;
            let mut field = 0;
            while field < #name::VERTEX_ATTRIBUTES.len() {
                ::core::assert!(
                    #name::VERTEX_OFFSETS[field] == end,
                    "VertexLayout requires field offsets to match tight packing"
                );
                end += #name::VERTEX_ATTRIBUTES[field].byte_size();
                field += 1;
            }
            ::core::assert!(
                #name::VERTEX_STRIDE == end,
                "VertexLayout requires the record stride to match tight packing"
            );
        };
    })
}

fn check_repr(input: &DeriveInput) -> Result<()> {
    let mut has_c = false;
    for attr in &input.attrs {
        if attr.path().is_ident("repr") {
            attr.parse_nested_meta(|meta| {
                if !meta.path.is_ident("C") || has_c {
                    return Err(meta.error("VertexLayout supports only #[repr(C)]"));
                }
                has_c = true;
                Ok(())
            })?;
        }
    }
    if !has_c {
        return Err(Error::new(
            input.ident.span(),
            "VertexLayout requires #[repr(C)]",
        ));
    }
    Ok(())
}

fn field_selection(field: &Field) -> Result<Selection> {
    let mut attrs = field
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("baozi"));
    let attr = attrs.next().ok_or_else(|| {
        Error::new_spanned(field, "vertex field requires a #[baozi(...)] semantic")
    })?;
    if let Some(extra) = attrs.next() {
        return Err(Error::new_spanned(
            extra,
            "expected one semantic per vertex field",
        ));
    }
    attr.parse_args()
}

struct Selection {
    semantic: Ident,
    set: u32,
}

impl Parse for Selection {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let name: Ident = input.parse()?;
        let (semantic, indexed) = match name.to_string().as_str() {
            "position" => ("POSITION", false),
            "normal" => ("NORMAL", false),
            "tangent" => ("TANGENT", false),
            "uv" => ("UV", true),
            "color" => ("COLOR", true),
            "joints" => ("JOINTS", true),
            "weights" => ("WEIGHTS", true),
            _ => return Err(Error::new(name.span(), "unknown vertex semantic")),
        };
        let set = if input.peek(syn::token::Paren) {
            if !indexed {
                return Err(input.error("this vertex semantic does not take a set index"));
            }
            let args;
            parenthesized!(args in input);
            let index: LitInt = args.parse()?;
            if !matches!(index.suffix(), "" | "u32") || !args.is_empty() {
                return Err(Error::new(index.span(), "expected a u32 set index"));
            }
            index.base10_parse()?
        } else {
            0
        };
        let _: Option<Token![,]> = input.parse()?;
        if !input.is_empty() {
            return Err(input.error("expected one semantic per vertex field"));
        }
        Ok(Self {
            semantic: Ident::new(semantic, name.span()),
            set,
        })
    }
}

fn eval_pack_path(input: &DeriveInput) -> Result<Tokens> {
    let mut attrs = input
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("baozi"));
    if let Some(attr) = attrs.next() {
        if let Some(extra) = attrs.next() {
            return Err(Error::new_spanned(
                extra,
                "expected at most one #[baozi(crate = path)] on the struct",
            ));
        }
        let path = attr.parse_args_with(|args: ParseStream<'_>| {
            args.parse::<Token![crate]>()?;
            args.parse::<Token![=]>()?;
            let path = Path::parse_mod_style(args)?;
            args.parse::<Option<Token![,]>>()?;
            Ok(path)
        })?;
        return Ok(quote!(#path::pack));
    }
    if let Ok(found) = crate_name("baozi-eval") {
        let name = crate_ident(found, "baozi_eval");
        return Ok(quote!(::#name::pack));
    }
    if let Ok(found) = crate_name("baozi") {
        let name = crate_ident(found, "baozi");
        return Ok(quote!(::#name::eval::pack));
    }
    Err(Error::new(
        Span::call_site(),
        "VertexLayout requires `baozi-eval` with `derive` or `baozi` with `eval-derive`",
    ))
}

fn crate_ident(found: FoundCrate, original: &str) -> Ident {
    let name = match &found {
        FoundCrate::Itself => original,
        FoundCrate::Name(alias) => alias,
    };
    Ident::new_raw(name, Span::call_site())
}
