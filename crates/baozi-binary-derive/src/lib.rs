#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Implements the `BinaryRead` derive re-exported by `baozi-import`.

use std::collections::HashSet;

use proc_macro::TokenStream;
use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::{Span, TokenStream as Tokens};
use quote::quote;
use syn::{
    Data, DataStruct, DeriveInput, Error, Expr, Field, Fields, GenericArgument, Ident, Lifetime,
    LitByteStr, LitStr, Path, PathArguments, Result, Type, WherePredicate,
    meta::ParseNestedMeta,
    parse::Parse,
    parse_macro_input, parse_quote_spanned,
    spanned::Spanned,
    visit::{self, Visit},
};

/// Derives sequential, byte-order-aware binary reads for a named struct.
///
/// Use the re-export from `baozi_import::util` for the complete attribute
/// reference, including bounded arrays, fixed strings, signatures and assertions.
#[proc_macro_derive(BinaryRead, attributes(baozi))]
pub fn derive_binary_read(input: TokenStream) -> TokenStream {
    expand(parse_macro_input!(input as DeriveInput))
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

#[derive(Default)]
struct RecordOptions {
    endian: Option<LitStr>,
    magic: Option<LitByteStr>,
    crate_path: Option<Path>,
}

impl RecordOptions {
    fn read(input: &DeriveInput) -> Result<Self> {
        let mut result = Self::default();
        for attr in input
            .attrs
            .iter()
            .filter(|attr| attr.path().is_ident("baozi"))
        {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("endian") {
                    read_option(&mut result.endian, meta)
                } else if meta.path.is_ident("magic") {
                    read_option(&mut result.magic, meta)
                } else if meta.path.is_ident("crate") {
                    read_option(&mut result.crate_path, meta)
                } else {
                    Err(meta.error("expected `endian`, `magic` or `crate` on a BinaryRead struct"))
                }
            })?;
        }
        Ok(result)
    }
}

#[derive(Default)]
struct FieldOptions {
    endian: Option<LitStr>,
    count: Option<Ident>,
    max: Option<Expr>,
    fixed_str: Option<Expr>,
    encoding: Option<LitStr>,
    skip: Option<Expr>,
    assertion: Option<Expr>,
}

impl FieldOptions {
    fn read(field: &Field) -> Result<Self> {
        let mut result = Self::default();
        for attr in field
            .attrs
            .iter()
            .filter(|attr| attr.path().is_ident("baozi"))
        {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("endian") {
                    read_option(&mut result.endian, meta)
                } else if meta.path.is_ident("count") {
                    read_option(&mut result.count, meta)
                } else if meta.path.is_ident("max") {
                    read_option(&mut result.max, meta)
                } else if meta.path.is_ident("fixed_str") {
                    read_option(&mut result.fixed_str, meta)
                } else if meta.path.is_ident("encoding") {
                    read_option(&mut result.encoding, meta)
                } else if meta.path.is_ident("skip") {
                    read_option(&mut result.skip, meta)
                } else if meta.path.is_ident("assert") {
                    read_option(&mut result.assertion, meta)
                } else {
                    Err(meta.error("unknown BinaryRead field option"))
                }
            })?;
        }
        if result.count.is_some() != result.max.is_some() {
            return Err(Error::new(
                field.span(),
                "`count` and `max` must be specified together",
            ));
        }
        if result.encoding.is_some() && result.fixed_str.is_none() {
            return Err(Error::new(field.span(), "`encoding` requires `fixed_str`"));
        }
        let strategies = [
            result.count.is_some(),
            result.fixed_str.is_some(),
            result.skip.is_some(),
        ];
        if strategies.into_iter().filter(|selected| *selected).count() > 1 {
            return Err(Error::new(
                field.span(),
                "`count`, `fixed_str` and `skip` are mutually exclusive",
            ));
        }
        if result.endian.is_some() && (result.fixed_str.is_some() || result.skip.is_some()) {
            return Err(Error::new(
                field.span(),
                "`endian` cannot be used with `fixed_str` or `skip`",
            ));
        }
        Ok(result)
    }
}

fn read_option<T: Parse>(slot: &mut Option<T>, meta: ParseNestedMeta<'_>) -> Result<()> {
    if slot.is_some() {
        return Err(meta.error("duplicate BinaryRead option"));
    }
    *slot = Some(meta.value()?.parse()?);
    Ok(())
}

fn expand(input: DeriveInput) -> Result<Tokens> {
    let Data::Struct(DataStruct {
        fields: Fields::Named(fields),
        ..
    }) = &input.data
    else {
        return Err(Error::new(
            input.ident.span(),
            "BinaryRead requires a struct with named fields",
        ));
    };
    let options = RecordOptions::read(&input)?;
    let import = import_path(options.crate_path)?;
    let reader = Ident::new("__baozi_reader", Span::mixed_site());
    let start = Ident::new("__baozi_field_start", Span::mixed_site());

    let mut bounds = Vec::new();
    let mut processed = HashSet::new();
    let mut statements = Vec::new();
    let mut names = Vec::new();
    for field in &fields.named {
        let name = field.ident.as_ref().expect("named field");
        let options = FieldOptions::read(field)?;
        if let Some(count) = &options.count
            && !processed.contains(count)
        {
            return Err(Error::new(
                count.span(),
                "`count` must name a previously read field",
            ));
        }
        let ty = &field.ty;
        let read = field_read(&options, ty, &reader, &start, &import)?;
        if let Some(bound) = field_bound(&options, ty, &input, &import) {
            bounds.push(bound);
        }
        let assertion = options.assertion.map(|expr| {
            quote! {
                if #expr {} else {
                    return ::core::result::Result::Err(#reader.invalid_since(
                        #start,
                        ::core::concat!("binary assertion failed for field `", ::core::stringify!(#name), "`"),
                    ));
                }
            }
        });
        statements.push(quote! {
            let #start = #reader.position();
            let #name: #ty = #read;
            #assertion
        });
        processed.insert(name);
        names.push(name);
    }

    let magic = options
        .magic
        .map(|magic| quote!(#reader.expect_magic(#magic)?;));
    let body = quote!({
        #magic
        #(#statements)*
        ::core::result::Result::Ok(Self { #(#names),* })
    });
    let body = scoped_read(body, options.endian.as_ref(), &reader, &import)?;
    let name = &input.ident;
    let mut generics = input.generics;
    if !bounds.is_empty() {
        generics.make_where_clause().predicates.extend(bounds);
    }
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();

    Ok(quote! {
        #[automatically_derived]
        impl #impl_generics #import::util::BinaryRead for #name #ty_generics #where_clause {
            fn read_from(#reader: &mut #import::util::binary::BinaryReader<'_>)
                -> ::core::result::Result<Self, #import::ImportError>
            {
                #reader.read_record(|#reader| #body)
            }
        }
    })
}

fn field_bound(
    options: &FieldOptions,
    ty: &Type,
    record: &DeriveInput,
    import: &Tokens,
) -> Option<WherePredicate> {
    if record.generics.params.is_empty() || options.fixed_str.is_some() {
        return None;
    }
    if options.skip.is_some() {
        return uses_generic_parameter(ty, record, true)
            .then(|| parse_quote_spanned!(ty.span()=> #ty: ::core::default::Default));
    }
    let payload = if options.count.is_some() {
        vec_element(ty)?
    } else {
        ty
    };
    uses_generic_parameter(payload, record, false)
        .then(|| parse_quote_spanned!(payload.span()=> #payload: #import::util::BinaryRead))
}

fn vec_element(ty: &Type) -> Option<&Type> {
    let Type::Path(path) = ty else {
        return None;
    };
    let segment = path.path.segments.last()?;
    let PathArguments::AngleBracketed(args) = &segment.arguments else {
        return None;
    };
    match args.args.first()? {
        GenericArgument::Type(element) if segment.ident == "Vec" => Some(element),
        _ => None,
    }
}

fn uses_generic_parameter(ty: &Type, record: &DeriveInput, count_self: bool) -> bool {
    struct GenericUse<'a> {
        record: &'a DeriveInput,
        count_self: bool,
        found: bool,
    }

    impl<'ast> Visit<'ast> for GenericUse<'_> {
        fn visit_path(&mut self, path: &'ast Path) {
            if self.found {
                return;
            }
            if path.leading_colon.is_none()
                && let Some(segment) = path.segments.first()
            {
                if segment.ident == "Self" {
                    self.found = self.count_self;
                    return;
                }
                let generics = &self.record.generics;
                self.found = generics
                    .type_params()
                    .map(|parameter| &parameter.ident)
                    .chain(generics.const_params().map(|parameter| &parameter.ident))
                    .any(|parameter| *parameter == segment.ident);
                if !self.count_self
                    && (path.segments.len() == 1
                        || (path.segments.len() == 2 && segment.ident == "self"))
                    && path
                        .segments
                        .last()
                        .is_some_and(|last| last.ident == self.record.ident)
                {
                    return;
                }
            }
            if !self.found {
                visit::visit_path(self, path);
            }
        }

        fn visit_lifetime(&mut self, lifetime: &'ast Lifetime) {
            self.found |= self
                .record
                .generics
                .lifetimes()
                .any(|parameter| parameter.lifetime.ident == lifetime.ident);
        }
    }

    let mut visitor = GenericUse {
        record,
        count_self,
        found: false,
    };
    visitor.visit_type(ty);
    visitor.found
}

fn field_read(
    options: &FieldOptions,
    ty: &syn::Type,
    reader: &Ident,
    start: &Ident,
    import: &Tokens,
) -> Result<Tokens> {
    let checked_len = |value: &dyn quote::ToTokens, message: &str| {
        quote! {
            <::core::primitive::usize as ::core::convert::TryFrom<_>>::try_from(#value)
                .map_err(|_| #reader.invalid_since(#start, #message))?
        }
    };
    let read = if let (Some(count), Some(max)) = (&options.count, &options.max) {
        let count = checked_len(count, "binary array count does not fit usize");
        let max = checked_len(max, "binary array maximum does not fit usize");
        let element_count = Ident::new("__baozi_count", Span::mixed_site());
        let maximum = Ident::new("__baozi_maximum", Span::mixed_site());
        quote!({
            let #element_count = #count;
            let #maximum = #max;
            #reader.read_counted(#element_count, #maximum)
        })
    } else if let Some(width) = &options.fixed_str {
        let width = checked_len(width, "binary string width does not fit usize");
        let encoding = match options.encoding.as_ref().map(LitStr::value).as_deref() {
            None | Some("utf8") => "Utf8",
            Some("gbk") => "Gbk",
            Some("shift_jis") => "ShiftJis",
            Some(_) => {
                return Err(Error::new(
                    options.encoding.span(),
                    "expected `utf8`, `gbk` or `shift_jis`",
                ));
            }
        };
        let encoding = Ident::new(encoding, Span::call_site());
        let length = Ident::new("__baozi_length", Span::mixed_site());
        quote!({
            let #length = #width;
            #reader.read_fixed_string(#length, #import::util::text::TextEncoding::#encoding)
        })
    } else if let Some(width) = &options.skip {
        let width = checked_len(width, "binary skip length does not fit usize");
        let length = Ident::new("__baozi_length", Span::mixed_site());
        quote!({
            let #length = #width;
            #reader.skip(#length)?;
            ::core::result::Result::<_, #import::ImportError>::Ok(
                <#ty as ::core::default::Default>::default(),
            )
        })
    } else {
        quote!(<#ty as #import::util::BinaryRead>::read_from(#reader))
    };
    let read = scoped_read(read, options.endian.as_ref(), reader, import)?;
    Ok(quote!(#read?))
}

fn scoped_read(
    read: Tokens,
    endian: Option<&LitStr>,
    reader: &Ident,
    import: &Tokens,
) -> Result<Tokens> {
    let Some(endian) = endian else {
        return Ok(read);
    };
    let name = match endian.value().as_str() {
        "le" => "Little",
        "be" => "Big",
        _ => return Err(Error::new(endian.span(), "expected `le` or `be`")),
    };
    let name = Ident::new(name, endian.span());
    Ok(quote!(#reader.with_endian(#import::util::binary::BinaryEndian::#name, |#reader| #read)))
}

fn import_path(explicit: Option<Path>) -> Result<Tokens> {
    if let Some(path) = explicit {
        return Ok(quote!(#path));
    }
    for (name, canonical) in [("baozi-import", "baozi_import"), ("baozi", "baozi")] {
        if let Ok(found) = crate_name(name) {
            let alias = match &found {
                FoundCrate::Itself => canonical,
                FoundCrate::Name(alias) => alias,
            };
            let ident = Ident::new_raw(alias, Span::call_site());
            return Ok(if name == "baozi" {
                quote!(::#ident::import)
            } else {
                quote!(::#ident)
            });
        }
    }
    Err(Error::new(
        Span::call_site(),
        "BinaryRead requires `baozi-import` or `baozi` with the `binary-derive` feature",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skipped_concrete_types_do_not_enter_the_public_impl_bounds() {
        let record = syn::parse_quote! {
            #[baozi(crate = baozi_import)]
            pub struct Record<Value> {
                #[baozi(skip = 1)]
                padding: PrivatePadding,
                value: Value,
            }
        };
        let implementation: syn::ItemImpl = syn::parse2(expand(record).unwrap()).unwrap();
        let predicates = &implementation.generics.where_clause.unwrap().predicates;
        assert_eq!(predicates.len(), 1);
        assert!(matches!(
            predicates.first(),
            Some(WherePredicate::Type(predicate))
                if matches!(&predicate.bounded_ty, Type::Path(path) if path.path.is_ident("Value"))
        ));
    }
}
