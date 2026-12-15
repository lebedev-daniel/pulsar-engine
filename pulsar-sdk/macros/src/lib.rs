use proc_macro::TokenStream;
use syn::LitStr;

mod entity;
mod game_rules;

/// Registers a concrete entity declared in a module.
#[proc_macro_derive(Entity, attributes(entity, property))]
pub fn derive_entity(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as syn::DeriveInput);
    entity::expand(input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Registers catalog metadata for a concrete GameRules type declared in a module.
///
/// `#[game_rules(id = "…")]` requires a hyphenated UUID. Optional arguments
/// are `name = "…"` for a display name, `default` for the module fallback,
/// and `crate = path` for a renamed SDK dependency.
#[proc_macro_derive(GameRules, attributes(game_rules))]
pub fn derive_game_rules(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as syn::DeriveInput);
    game_rules::expand(input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

fn nonempty_string(value: LitStr) -> syn::Result<LitStr> {
    if value.value().trim().is_empty() {
        return Err(syn::Error::new(value.span(), "expected a nonempty string"));
    }
    Ok(value)
}
