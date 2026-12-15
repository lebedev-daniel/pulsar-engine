use std::collections::BTreeSet;

use proc_macro2::{Ident, Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::ext::IdentExt;
use syn::spanned::Spanned;
use syn::{Attribute, Data, DeriveInput, Expr, Field, Lit, LitStr, Member, Path, Type, UnOp};

pub(crate) fn expand(input: DeriveInput) -> syn::Result<TokenStream> {
    let ident = input.ident;
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new(
            ident.span(),
            "Entity requires a concrete struct",
        ));
    }
    let Data::Struct(data) = input.data else {
        return Err(syn::Error::new(
            ident.span(),
            "Entity can only be derived for a struct",
        ));
    };

    let options = EntityOptions::parse(&input.attrs)?;
    let sdk = options
        .sdk
        .unwrap_or_else(|| syn::parse_quote!(::pulsar_sdk));
    let support = quote!(#sdk::__private);
    let type_name = LitStr::new(&ident.unraw().to_string(), ident.span());
    let display_name = options.name.unwrap_or_else(|| type_name.clone());
    let value = Ident::new("value", Span::mixed_site());
    let entity = Ident::new("entity", Span::mixed_site());
    let values = Ident::new("values", Span::mixed_site());
    let tick = if options.tick {
        quote!(::core::option::Option::Some(#support::tick_entity::<#ident>))
    } else {
        quote!(::core::option::Option::None)
    };

    let mut keys = BTreeSet::new();
    let mut descriptors = Vec::new();
    let mut assignments = Vec::new();
    for (field_index, field) in data.fields.iter().enumerate() {
        let Some(property) = Property::parse(field_index, field)? else {
            continue;
        };
        let Property {
            member,
            ty,
            key,
            default,
        } = property;
        if !keys.insert(key.value()) {
            return Err(syn::Error::new(
                key.span(),
                format!("duplicate property key `{}`", key.value()),
            ));
        }
        let index = descriptors.len();
        let default = match default {
            Some(default) => {
                let value = literal_default(default, &support)?;
                quote!(::core::option::Option::Some(#value))
            }
            None => quote!(::core::option::Option::None),
        };
        descriptors.push(quote_spanned! {ty.span()=>
            #support::PropertyDescriptor::of::<#ty>(#key, #default)
        });
        assignments.push(quote! {
            #entity.#member = PROPERTIES[#index].take::<#ty>(&mut #values)?;
        });
    }

    let count = descriptors.len();
    let mutable = (count != 0).then(|| quote!(mut));
    let path = quote!(::core::concat!(::core::module_path!(), "::", #type_name));
    Ok(quote! {
        impl #sdk::Entity for #ident {
            const TYPE_ID: #sdk::EntityTypeId = #support::entity_type_id(#path);
        }

        const _: () = {
            // A block-local struct has no persistent module-qualified name.
            let _: fn(#ident) -> self::#ident = |#value| #value;

            static PROPERTIES: [#support::PropertyDescriptor; #count] = [#(#descriptors),*];

            fn construct(#mutable #values: #support::PropertyValues)
                -> ::core::result::Result<::std::boxed::Box<dyn ::core::any::Any>, #support::PropertyError>
            {
                let #mutable #entity = <#ident as ::core::default::Default>::default();
                #(#assignments)*
                #support::finish_properties(#values)?;
                ::core::result::Result::Ok(::std::boxed::Box::new(#entity))
            }

            #[#support::linkme::distributed_slice(#support::ENTITY_REGISTRATIONS)]
            #[linkme(crate = #support::linkme)]
            static REGISTRATION: #support::EntityRegistration = #support::EntityRegistration {
                id: <#ident as #sdk::Entity>::TYPE_ID,
                path: #path,
                name: #display_name,
                properties: &PROPERTIES,
                construct,
                concrete_type: ::core::any::TypeId::of::<#ident>,
                init: #support::init_entity::<#ident>,
                tick: #tick,
            };
        };
    })
}

#[derive(Default)]
struct EntityOptions {
    name: Option<LitStr>,
    sdk: Option<Path>,
    tick: bool,
}

impl EntityOptions {
    fn parse(attributes: &[Attribute]) -> syn::Result<Self> {
        let mut options = Self::default();
        if let Some(attribute) = helper_attribute(attributes, "entity", "property")? {
            attribute.parse_nested_meta(|meta| {
                if meta.path.is_ident("name") && options.name.is_none() {
                    options.name = Some(nonempty_string(meta.value()?.parse()?)?);
                } else if meta.path.is_ident("crate") && options.sdk.is_none() {
                    options.sdk = Some(meta.value()?.call(Path::parse_mod_style)?);
                } else if meta.path.is_ident("tick") && !options.tick {
                    options.tick = true;
                } else {
                    return Err(meta.error("unknown or repeated entity option"));
                }
                Ok(())
            })?;
        }
        Ok(options)
    }
}

struct Property<'a> {
    member: Member,
    ty: &'a Type,
    key: LitStr,
    default: Option<Expr>,
}

impl<'a> Property<'a> {
    fn parse(index: usize, field: &'a Field) -> syn::Result<Option<Self>> {
        let Some(attribute) = helper_attribute(&field.attrs, "property", "entity")? else {
            return Ok(None);
        };
        let mut key = None;
        let mut default = None;
        if !matches!(attribute.meta, syn::Meta::Path(_)) {
            attribute.parse_nested_meta(|meta| {
                if meta.path.is_ident("key") && key.is_none() {
                    key = Some(nonempty_string(meta.value()?.parse()?)?);
                } else if meta.path.is_ident("default") && default.is_none() {
                    default = Some(meta.value()?.parse()?);
                } else {
                    return Err(meta.error("unknown or repeated property option"));
                }
                Ok(())
            })?;
        }

        let member = match &field.ident {
            Some(ident) => {
                key.get_or_insert_with(|| LitStr::new(&ident.unraw().to_string(), ident.span()));
                Member::Named(ident.clone())
            }
            None => Member::Unnamed(index.into()),
        };
        let key = key.ok_or_else(|| {
            syn::Error::new_spanned(attribute, "a tuple property requires an explicit key")
        })?;
        Ok(Some(Self {
            member,
            ty: &field.ty,
            key,
            default,
        }))
    }
}

fn helper_attribute<'a>(
    attributes: &'a [Attribute],
    expected: &str,
    misplaced: &str,
) -> syn::Result<Option<&'a Attribute>> {
    let mut found = None;
    for attribute in attributes {
        if attribute.path().is_ident(misplaced) {
            return Err(syn::Error::new_spanned(
                attribute,
                format!("misplaced `#[{misplaced}]` attribute"),
            ));
        }
        if attribute.path().is_ident(expected) && found.replace(attribute).is_some() {
            return Err(syn::Error::new_spanned(
                attribute,
                format!("repeated `#[{expected}]` attribute"),
            ));
        }
    }
    Ok(found)
}

fn nonempty_string(value: LitStr) -> syn::Result<LitStr> {
    if value.value().trim().is_empty() {
        return Err(syn::Error::new(value.span(), "expected a nonempty string"));
    }
    Ok(value)
}

fn literal_default(value: Expr, support: &TokenStream) -> syn::Result<TokenStream> {
    let span = value.span();
    let (negative, literal) = match &value {
        Expr::Lit(expr) => (false, &expr.lit),
        Expr::Unary(expr) if matches!(expr.op, UnOp::Neg(_)) => match &*expr.expr {
            Expr::Lit(expr) => (true, &expr.lit),
            _ => return Err(invalid_default(span)),
        },
        _ => return Err(invalid_default(span)),
    };
    let kind = match literal {
        Lit::Bool(_) if !negative => quote!(Bool),
        Lit::Str(_) if !negative => quote!(String),
        Lit::Int(literal) if matches!(literal.suffix(), "" | "i32") => {
            let magnitude = literal.base10_parse::<u64>()?;
            let limit = i32::MAX as u64 + u64::from(negative);
            if magnitude > limit {
                return Err(syn::Error::new(
                    span,
                    "property default is outside the i32 range",
                ));
            }
            quote!(I32)
        }
        Lit::Float(literal) if matches!(literal.suffix(), "" | "f32") => {
            if !literal.base10_parse::<f32>()?.is_finite() {
                return Err(syn::Error::new(
                    span,
                    "f32 property defaults must be finite",
                ));
            }
            quote!(F32)
        }
        _ => return Err(invalid_default(span)),
    };
    Ok(quote_spanned!(span=> #support::PropertyDefault::#kind(#value)))
}

fn invalid_default(span: Span) -> syn::Error {
    syn::Error::new(
        span,
        "expected a bool, i32, finite f32, or string literal default",
    )
}
