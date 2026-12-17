use proc_macro2::{Ident, Span, TokenStream};
use quote::quote;
use syn::ext::IdentExt;
use syn::{Attribute, Data, DeriveInput, LitStr, Path};

use crate::nonempty_string;

pub(crate) fn expand(input: DeriveInput) -> syn::Result<TokenStream> {
    let ident = input.ident;
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new(
            ident.span(),
            "GameRules requires a concrete struct",
        ));
    }
    let Data::Struct(data) = input.data else {
        return Err(syn::Error::new(
            ident.span(),
            "GameRules can only be derived for a struct",
        ));
    };
    for field in &data.fields {
        if let Some(attribute) = field
            .attrs
            .iter()
            .find(|attr| attr.path().is_ident("game_rules"))
        {
            return Err(syn::Error::new_spanned(
                attribute,
                "`#[game_rules]` must be on the GameRules struct",
            ));
        }
    }

    let options = GameRulesOptions::parse(&input.attrs)?;
    let sdk = options
        .sdk
        .unwrap_or_else(|| syn::parse_quote!(::pulsar_sdk));
    let support = quote!(#sdk::__private);
    let type_name = LitStr::new(&ident.unraw().to_string(), ident.span());
    let display_name = options.name.unwrap_or_else(|| type_name.clone());
    let is_default = options.is_default;
    let tick = if options.tick {
        quote!(::core::option::Option::Some(#support::tick_game_rules::<#ident>))
    } else {
        quote!(::core::option::Option::None)
    };
    let value = Ident::new("value", Span::mixed_site());
    let path = quote!(::core::concat!(::core::module_path!(), "::", #type_name));
    let id = match options.id {
        Some(id) => quote!(#sdk::GameRulesTypeId([#(#id),*])),
        None => quote!(#support::game_rules_type_id(#path)),
    };

    Ok(quote! {
        impl #sdk::GameRules for #ident {
            const TYPE_ID: #sdk::GameRulesTypeId = #id;
        }

        const _: () = {
            // Catalog paths identify module-scope declarations.
            let _: fn(#ident) -> self::#ident = |#value| #value;

            #[#support::linkme::distributed_slice(#support::GAME_RULES_REGISTRATIONS)]
            #[linkme(crate = #support::linkme)]
            static REGISTRATION: #support::GameRulesRegistration = #support::GameRulesRegistration {
                id: <#ident as #sdk::GameRules>::TYPE_ID,
                path: #path,
                name: #display_name,
                is_default: #is_default,
                construct: #support::construct_game_rules::<#ident>,
                init: #support::init_game_rules::<#ident>,
                tick: #tick,
                render_view: #support::render_view::<#ident>,
            };
        };
    })
}

#[derive(Default)]
struct GameRulesOptions {
    id: Option<[u8; 16]>,
    name: Option<LitStr>,
    sdk: Option<Path>,
    is_default: bool,
    tick: bool,
}

impl GameRulesOptions {
    fn parse(attributes: &[Attribute]) -> syn::Result<Self> {
        let mut options = Self::default();
        let mut attributes = attributes
            .iter()
            .filter(|attr| attr.path().is_ident("game_rules"));
        let Some(attribute) = attributes.next() else {
            return Ok(options);
        };
        if let Some(repeated) = attributes.next() {
            return Err(syn::Error::new_spanned(
                repeated,
                "repeated `#[game_rules]` attribute",
            ));
        }

        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("id") && options.id.is_none() {
                let literal: LitStr = meta.value()?.parse()?;
                let id = parse_uuid(&literal.value()).ok_or_else(|| {
                    syn::Error::new(literal.span(), "expected a UUID in 8-4-4-4-12 hex form")
                })?;
                options.id = Some(id);
            } else if meta.path.is_ident("name") && options.name.is_none() {
                options.name = Some(nonempty_string(meta.value()?.parse()?)?);
            } else if meta.path.is_ident("crate") && options.sdk.is_none() {
                options.sdk = Some(meta.value()?.call(Path::parse_mod_style)?);
            } else if meta.path.is_ident("default") && !options.is_default {
                options.is_default = true;
            } else if meta.path.is_ident("tick") && !options.tick {
                options.tick = true;
            } else {
                return Err(meta.error("unknown or repeated GameRules option"));
            }
            Ok(())
        })?;
        Ok(options)
    }
}

fn parse_uuid(text: &str) -> Option<[u8; 16]> {
    let bytes = text.as_bytes();
    if bytes.len() != 36
        || [8, 13, 18, 23]
            .into_iter()
            .any(|index| bytes[index] != b'-')
    {
        return None;
    }
    let mut digits = text.bytes().filter(|&byte| byte != b'-');
    let mut id = [0; 16];
    for byte in &mut id {
        let high = digits.next().and_then(hex_digit)?;
        let low = digits.next().and_then(hex_digit)?;
        *byte = (high << 4) | low;
    }
    Some(id)
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
