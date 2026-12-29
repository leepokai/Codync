//! `#[derive(Handoff)]`: every field of a host actor says what a new host does with it
//! (docs/architecture/agent-shim/handoff-state.md#every-field-classified-checked-by-the-compiler):
//!
//! - `#[handoff(durable)]`: written to the database as it changes, read back by the next host;
//! - `#[handoff(derived = "how")]`: recomputed, or asked again of its owner, never stored;
//! - `#[handoff(live = "intent")]`: a connection or a running future, whose intent is stored instead.
//!
//! A field without one, or with more than one, doesn't build. The durable fields' names come out as
//! `HANDOFF_DURABLE` (in test builds), which the host's test checks against the rows that store them.

use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use quote::quote;
use syn::{Data, DeriveInput, Fields, LitStr, parse_macro_input};

const CHOICES: &str = "#[handoff(durable)], #[handoff(derived = \"how\")] or #[handoff(live = \"intent\")] \
    (docs/plans/host-handoff-state.md#every-field-classified-checked-by-the-compiler)";

#[proc_macro_derive(Handoff, attributes(handoff))]
pub fn derive(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand(&input).unwrap_or_else(syn::Error::into_compile_error).into()
}

/// What a field is to a new host.
#[derive(Debug, PartialEq, Eq)]
enum Class {
    Durable,
    Derived,
    Live,
}

fn expand(input: &DeriveInput) -> syn::Result<Tokens> {
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new_spanned(&input.ident, "Handoff is for structs"));
    };
    let Fields::Named(fields) = &data.fields else {
        return Err(syn::Error::new_spanned(&input.ident, "Handoff is for structs with named fields"));
    };
    let mut durable = Vec::new();
    let mut errors: Option<syn::Error> = None;
    for field in &fields.named {
        let name = field.ident.as_ref().expect("a named field has a name");
        match class(field) {
            Ok(Class::Durable) => durable.push(name.to_string()),
            Ok(_) => {}
            Err(error) => match &mut errors {
                Some(all) => all.combine(error),
                None => errors = Some(error),
            },
        }
    }
    if let Some(errors) = errors {
        return Err(errors);
    }
    let ident = &input.ident;
    let (impl_generics, type_generics, where_clause) = input.generics.split_for_impl();
    Ok(quote! {
        impl #impl_generics #ident #type_generics #where_clause {
            /// The fields a new host reads back from the database.
            #[cfg(test)]
            pub(crate) const HANDOFF_DURABLE: &'static [&'static str] = &[#(#durable),*];
        }
    })
}

/// The class `field`'s one `#[handoff(…)]` gives it.
fn class(field: &syn::Field) -> syn::Result<Class> {
    let name = field.ident.as_ref().expect("a named field has a name");
    let mut attrs = field.attrs.iter().filter(|attr| attr.path().is_ident("handoff"));
    let (Some(attr), None) = (attrs.next(), attrs.next()) else {
        return Err(syn::Error::new_spanned(field, format!("`{name}` needs exactly one of {CHOICES}")));
    };
    let mut class = None;
    attr.parse_nested_meta(|meta| {
        if class.is_some() {
            return Err(meta.error(format!("one class only: {CHOICES}")));
        }
        let found = if meta.path.is_ident("durable") {
            Class::Durable
        } else if meta.path.is_ident("derived") {
            Class::Derived
        } else if meta.path.is_ident("live") {
            Class::Live
        } else {
            return Err(meta.error(format!("unknown class; use {CHOICES}")));
        };
        if found != Class::Durable {
            let why: LitStr = meta.value()?.parse()?;
            if why.value().trim().is_empty() {
                return Err(syn::Error::new_spanned(why, "say how the next host gets it"));
            }
        }
        class = Some(found);
        Ok(())
    })?;
    class.ok_or_else(|| syn::Error::new_spanned(attr, format!("say which: {CHOICES}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    fn expanded(input: &DeriveInput) -> Result<String, String> {
        expand(input).map(|tokens| tokens.to_string()).map_err(|error| error.to_string())
    }

    #[test]
    fn the_durable_fields_are_listed() {
        let input = parse_quote! {
            struct Actor {
                #[handoff(durable)] turn: Option<i64>,
                #[handoff(derived = "the bot's row")] cfg: Cfg,
                #[handoff(live = "the shim holds it")] conn: Conn,
            }
        };
        let out = expanded(&input).unwrap();
        assert!(out.contains("HANDOFF_DURABLE"), "{out}");
        assert!(out.contains("& [\"turn\"]"), "{out}");
    }

    #[test]
    fn a_field_nobody_classified_doesnt_build() {
        let missing = parse_quote! { struct Actor { #[handoff(durable)] turn: i64, seg: Seg, tools: Tools } };
        let error = expanded(&missing).unwrap_err();
        assert!(error.contains("`seg` needs exactly one of"), "{error}");
        let twice = parse_quote! { struct Actor { #[handoff(durable)] #[handoff(durable)] turn: i64 } };
        assert!(expanded(&twice).unwrap_err().contains("exactly one"));
        let unsaid = parse_quote! { struct Actor { #[handoff(derived = " ")] turn: i64 } };
        assert!(expanded(&unsaid).unwrap_err().contains("say how"));
        let unknown = parse_quote! { struct Actor { #[handoff(kept)] turn: i64 } };
        assert!(expanded(&unknown).unwrap_err().contains("unknown class"));
        let bare = parse_quote! { struct Actor { #[handoff(live)] turn: i64 } };
        assert!(expanded(&bare).is_err(), "live says its intent");
    }
}
