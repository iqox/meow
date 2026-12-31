#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use quote::{format_ident, quote};
use syn::ext::IdentExt;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{
    Data, DeriveInput, Error, Expr, ExprLit, FnArg, Ident, ItemFn, Lit, Pat, Token, Type,
    parse_macro_input,
};

include!("events.rs");

type EventShape = (&'static str, &'static str, &'static [&'static str], bool);

macro_rules! event_shapes {
    ($(($name:literal, $variant:literal, [$(($field:literal, $kind:literal)),*], $answer:ident, $description:literal),)*) => {
        &[$(($name, $variant, &[$($field),*], is_text!($answer)),)*]
    };
}

macro_rules! is_text {
    (text) => {
        true
    };
    ($other:ident) => {
        false
    };
}

const EVENTS: &[EventShape] = event_catalog!(event_shapes);

#[proc_macro_attribute]
pub fn event(_: TokenStream, item: TokenStream) -> TokenStream {
    let function = parse_macro_input!(item as ItemFn);
    let call = expand_event(&function).unwrap_or_else(Error::into_compile_error);
    quote!(#function #call).into()
}

#[proc_macro_attribute]
pub fn command(options: TokenStream, item: TokenStream) -> TokenStream {
    let function = parse_macro_input!(item as ItemFn);
    let call = expand_command(options, &function).unwrap_or_else(Error::into_compile_error);
    quote!(#function #call).into()
}

#[proc_macro_derive(Choice)]
pub fn choice(item: TokenStream) -> TokenStream {
    let choice = parse_macro_input!(item as DeriveInput);
    expand_choice(&choice)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

fn expand_choice(choice: &DeriveInput) -> Result<Tokens, Error> {
    let Data::Enum(listed) = &choice.data else {
        return Err(Error::new_spanned(choice, "only an enum lists choices"));
    };
    if listed.variants.is_empty() {
        return Err(Error::new_spanned(choice, "write at least one choice"));
    }
    let mut variants = Vec::new();
    let mut names = Vec::new();
    for variant in &listed.variants {
        if !variant.fields.is_empty() {
            return Err(Error::new_spanned(variant, "a choice has no values inside"));
        }
        let name = command_word(&variant.ident.unraw().to_string());
        if name == "true" || name == "false" {
            return Err(Error::new_spanned(variant, "use `bool` for true and false"));
        }
        variants.push(&variant.ident);
        names.push(name);
    }
    let own = &choice.ident;
    Ok(quote! {
        impl ::meow::inner::Argument for #own {
            fn kind() -> ::meow::inner::Kind {
                ::meow::inner::choices(&[#(#names),*])
            }

            fn read(
                value: ::core::option::Option<::meow::inner::Value>,
            ) -> ::core::option::Option<Self> {
                let ::meow::inner::Value::Text(chosen) = value? else {
                    return ::core::option::Option::None;
                };
                match chosen.as_str() {
                    #(#names => ::core::option::Option::Some(Self::#variants),)*
                    _ => ::core::option::Option::None,
                }
            }
        }
    })
}

fn command_word(variant: &str) -> String {
    let mut word = String::new();
    for sign in variant.chars() {
        if sign.is_ascii_uppercase() && !word.is_empty() && !word.ends_with('_') {
            word.push('_');
        }
        word.push(sign.to_ascii_lowercase());
    }
    word
}

fn expand_event(function: &ItemFn) -> Result<Tokens, Error> {
    let name = &function.sig.ident;
    let known = EVENTS.iter().find(|(event, ..)| name == event);
    let Some((event, variant, fields, text)) = known else {
        let written = name.to_string();
        let help = EVENTS
            .iter()
            .map(|(event, ..)| *event)
            .min_by_key(|event| (distance(&written, event), !event.starts_with(&written)))
            .map_or_else(String::new, |event| format!("did you mean `{event}`?"));
        return Err(Error::new(
            name.span(),
            format!("there is no event `{name}`. {help}"),
        ));
    };
    let state = state(function)?;
    let mut wanted = Vec::new();
    let mut given = Vec::new();
    for (parameter, kind) in parameters(function)? {
        if is_state(&kind) {
            given.push(quote!(state));
            continue;
        }
        if !fields.iter().any(|field| parameter == *field) {
            let help = if fields.is_empty() {
                "it has no event parameters".to_owned()
            } else {
                format!("valid parameters: {}", fields.join(", "))
            };
            return Err(Error::new(
                parameter.span(),
                format!("the event `{event}` has no `{parameter}`. {help}"),
            ));
        }
        if parameter == "cause" && *event != "death_message" {
            given.push(quote!(::meow::inner::cause()));
            continue;
        }
        given.push(quote!(::meow::inner::Known::know(#parameter)));
        wanted.push(parameter);
    }
    let work = keep(
        state.as_ref(),
        quote!(::core::convert::Into::into(#name(#(#given),*))),
    );
    let variant = format_ident!("{variant}");
    let export = format!("xo1:event:{event}");
    let (receive, fallback) = if *text {
        (
            quote!(::meow::inner::message_event),
            quote!(::core::option::Option::None),
        )
    } else {
        (quote!(::meow::inner::event), quote!(::meow::allow()))
    };
    Ok(quote! {
        const _: () = {
            #[unsafe(export_name = #export)]
            pub extern "C" fn call() {
                #receive(|event| match event {
                    ::meow::inner::Event::#variant { #(#wanted,)* .. } => #work,
                    _ => #fallback,
                });
            }
        };
    })
}

fn expand_command(options: TokenStream, function: &ItemFn) -> Result<Tokens, Error> {
    let name = &function.sig.ident;
    let options = Punctuated::<Expr, Token![,]>::parse_terminated.parse(options)?;
    let mut description = String::new();
    let mut for_operators = false;
    for option in options {
        match &option {
            Expr::Lit(ExprLit {
                lit: Lit::Str(text),
                ..
            }) => description = text.value(),
            Expr::Path(path) if path.path.is_ident("operator") => for_operators = true,
            _ => {
                return Err(Error::new_spanned(
                    option,
                    "write a description between quotes, or `operator`",
                ));
            }
        }
    }
    let state = state(function)?;
    let mut names = Vec::new();
    let mut kinds = Vec::new();
    let mut reads = Vec::new();
    let mut given = Vec::new();
    for (parameter, kind) in parameters(function)? {
        if is_state(&kind) {
            given.push(quote!(state));
            continue;
        }
        if reads.is_empty() && is_player(&kind) {
            reads.push(quote!(let #parameter = call.caller()?;));
        } else {
            reads.push(quote!(let #parameter = call.argument::<#kind>()?;));
            names.push(parameter.to_string());
            kinds.push(kind);
        }
        given.push(quote!(#parameter));
    }
    let work = keep(
        state.as_ref(),
        quote!(::meow::inner::Outcome::verdict(#name(#(#given),*))),
    );
    let export = format!("xo1:command:{name}");
    Ok(quote! {
        const _: () = {
            #[unsafe(export_name = #export)]
            pub extern "C" fn call() {
                let parameters = || vec![#(::meow::inner::parameter::<#kinds>(#names)),*];
                ::meow::inner::command(#description, #for_operators, parameters, |mut call| {
                    #(#reads)*
                    ::core::result::Result::Ok(#work)
                });
            }
        };
    })
}

fn parameters(function: &ItemFn) -> Result<Vec<(Ident, Type)>, Error> {
    let read = |input: &FnArg| match input {
        FnArg::Typed(typed) => match typed.pat.as_ref() {
            Pat::Ident(name) => Ok((name.ident.clone(), typed.ty.as_ref().clone())),
            other => Err(Error::new_spanned(other, "give this parameter a name")),
        },
        FnArg::Receiver(own) => Err(Error::new_spanned(own, "use a function without `self`")),
    };
    function.sig.inputs.iter().map(read).collect()
}

fn is_state(kind: &Type) -> bool {
    matches!(kind, Type::Reference(reference) if reference.mutability.is_some())
}

fn state(function: &ItemFn) -> Result<Option<Type>, Error> {
    let mut found = None;
    for (name, kind) in parameters(function)? {
        if let Type::Reference(reference) = kind
            && reference.mutability.is_some()
            && found.replace(*reference.elem).is_some()
        {
            return Err(Error::new(
                name.span(),
                "a function can use one `&mut` state, put both in one struct",
            ));
        }
    }
    Ok(found)
}

fn keep(state: Option<&Type>, work: Tokens) -> Tokens {
    match state {
        Some(state) => quote!(::meow::inner::with_state(|state: &mut #state| #work)),
        None => work,
    }
}

fn is_player(kind: &Type) -> bool {
    let Type::Path(path) = kind else {
        return false;
    };
    let last = path.path.segments.last();
    last.is_some_and(|last| last.ident == "Player")
}

fn distance(one: &str, other: &str) -> usize {
    let mut row: Vec<usize> = (0..=other.chars().count()).collect();
    for (line, sign) in one.chars().enumerate() {
        let mut corner = line;
        let mut left = line + 1;
        for (cell, place) in other.chars().zip(row.iter_mut().skip(1)) {
            let change = corner + usize::from(cell != sign);
            corner = *place;
            left = change.min(left + 1).min(*place + 1);
            *place = left;
        }
        if let Some(first) = row.first_mut() {
            *first = line + 1;
        }
    }
    row.last().copied().unwrap_or_default()
}
