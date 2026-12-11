//! The `#[tool]` attribute of the [intellect](https://docs.rs/intellect) crate.
//!
//! Use it through that crate's `macros` feature, which re-exports it as `intellect::tool` and
//! documents it there. The code it writes names `intellect` by that name.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::ext::IdentExt;
use syn::parse::Parser;
use syn::spanned::Spanned;
use syn::{
    Attribute, Error, Expr, FnArg, GenericArgument, Ident, ItemFn, Lit, LitStr, Meta, Pat,
    PathArguments, ReturnType, Type,
};

/// Makes a tool of a function: see `intellect::tool`.
#[proc_macro_attribute]
pub fn tool(
    options: proc_macro::TokenStream,
    function: proc_macro::TokenStream,
) -> proc_macro::TokenStream {
    expand(options.into(), function.into())
        .unwrap_or_else(|error| error.to_compile_error())
        .into()
}

/// What `#[tool(..)]` was given.
#[derive(Default)]
struct Options {
    /// The name the model calls the tool by, where it isn't the function's.
    name: Option<String>,
    sequential: bool,
}

impl Options {
    fn read(tokens: TokenStream) -> Result<Self, Error> {
        let mut options = Self::default();
        let parser = syn::meta::parser(|meta| {
            if meta.path.is_ident("name") {
                options.name = Some(meta.value()?.parse::<LitStr>()?.value());
                Ok(())
            } else if meta.path.is_ident("sequential") {
                options.sequential = true;
                Ok(())
            } else {
                Err(meta.error("expected `name = \"...\"` or `sequential`"))
            }
        });
        parser.parse2(tokens)?;
        Ok(options)
    }
}

/// One parameter of the function that the model fills in.
struct Field {
    /// The parameter's attributes: its doc comment, and any for serde or schemars.
    attributes: Vec<Attribute>,
    name: Ident,
    kind: Type,
}

fn expand(options: TokenStream, function: TokenStream) -> Result<TokenStream, Error> {
    let options = Options::read(options)?;
    let mut function: ItemFn = syn::parse2(function)?;
    let signature = &function.sig;
    if !signature.generics.params.is_empty() {
        let message = "a tool can't be generic: the model calls one function";
        return Err(Error::new(signature.generics.span(), message));
    }

    let description = docs(&function.attrs);
    if description.is_empty() {
        let message = "a tool needs a doc comment: the model reads it to know when to call it";
        return Err(Error::new(signature.ident.span(), message));
    }
    let documentation: Vec<Attribute> = function
        .attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident("doc"))
        .cloned()
        .collect();

    let Parameters {
        fields,
        passed,
        state,
    } = parameters(&mut function)?;

    let visibility = &function.vis;
    let function_name = &function.sig.ident;
    let tool = tool_name(function_name);
    let name = options
        .name
        .unwrap_or_else(|| function_name.unraw().to_string());
    let (generics, state, context) = match state {
        Some(state) => (quote!(), state, format_ident!("context")),
        None => (quote!(<__S>), quote!(__S), format_ident!("_context")),
    };
    let sequential = options.sequential.then(|| quote!(.sequential()));
    let private = quote!(::intellect::__private);
    let serde = LitStr::new("::intellect::__private::serde", Span::call_site());
    let schemars = LitStr::new("::intellect::__private::schemars", Span::call_site());
    let attributes = fields.iter().map(|field| &field.attributes);
    let names: Vec<&Ident> = fields.iter().map(|field| &field.name).collect();
    let kinds = fields.iter().map(|field| &field.kind);

    let call = call(&function, &context, &state, &passed);

    let link = format!(
        " The tool made of [`{}`] by `#[tool]`:",
        function_name.unraw()
    );
    Ok(quote! {
        #[allow(
            clippy::needless_pass_by_value,
            reason = "a tool owns the arguments the model gave it"
        )]
        #function

        #[doc = #link]
        #[doc = ""]
        #(#documentation)*
        #[derive(Clone, Copy, Debug)]
        #visibility struct #tool;

        const _: () = {
            #[derive(#private::serde::Deserialize, #private::schemars::JsonSchema)]
            #[serde(crate = #serde)]
            #[schemars(crate = #schemars)]
            struct __ToolArguments {
                #(#(#attributes)* #names: #kinds,)*
            }

            impl #generics ::intellect::Tool<#state> for #tool {
                fn spec(&self) -> ::intellect::ToolSpec {
                    ::intellect::ToolSpec::new(
                        #name,
                        #description,
                        #private::schema_of::<__ToolArguments>(),
                    )
                    #sequential
                }

                #call
            }
        };
    })
}

/// The tool's `call`: an `async fn` for a function that is one, and a plain function that
/// returns a finished future for one that isn't.
fn call(function: &ItemFn, context: &Ident, state: &TokenStream, passed: &[Passed]) -> TokenStream {
    let function_name = &function.sig.ident;
    let private = quote!(::intellect::__private);
    let fallible =
        returns_result(&function.sig.output).then(|| quote!(.map_err(::intellect::Error::tool)?));
    let signature = quote! {
        call(
            &self,
            #context: &::intellect::Context<'_, #state>,
            arguments: #private::Value,
        )
    };
    let output = quote!(::core::result::Result<::std::string::String, ::intellect::Error>);
    // The arguments stay in a struct, so that a parameter can't hide the function by its name.
    let unpack = quote!(let __arguments: __ToolArguments = #private::arguments(arguments)?;);
    let passed = passed.iter().map(|argument| match argument {
        Passed::Context => quote!(#context),
        Passed::Field(field) => quote!(__arguments.#field),
    });
    if function.sig.asyncness.is_some() {
        quote! {
            async fn #signature -> #output {
                #unpack
                let output = #function_name(#(#passed),*).await #fallible;
                #private::output(output)
            }
        }
    } else {
        quote! {
            fn #signature -> impl ::core::future::Future<Output = #output> {
                let run = || -> #output {
                    #unpack
                    let output = #function_name(#(#passed),*) #fallible;
                    #private::output(output)
                };
                ::core::future::ready(run())
            }
        }
    }
}

/// What the function is called with, for one parameter.
enum Passed {
    /// The call's context.
    Context,
    /// The argument of this name from the model.
    Field(Ident),
}

/// The name of the struct that is the tool: the function's name in `UpperCamelCase`, with
/// `Tool` after it, so that `add_to_total` gives `AddToTotalTool`.
fn tool_name(function: &Ident) -> Ident {
    let mut name: String = function
        .unraw()
        .to_string()
        .split('_')
        .map(|word| {
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(letters).collect()
            })
        })
        .collect();
    name.push_str("Tool");
    Ident::new(&name, function.span())
}

/// The parameters of the function.
struct Parameters {
    /// Those the model fills in.
    fields: Vec<Field>,
    /// What the function is called with, in its order.
    passed: Vec<Passed>,
    /// The state of the context, where the function takes one.
    state: Option<TokenStream>,
}

/// Reads the function's parameters: the context goes through as it is, the rest come from the
/// model.
fn parameters(function: &mut ItemFn) -> Result<Parameters, Error> {
    let mut fields = Vec::new();
    let mut passed = Vec::new();
    let mut state = None;
    for input in &mut function.sig.inputs {
        let FnArg::Typed(parameter) = input else {
            let message = "a tool is a free function, without `self`";
            return Err(Error::new(input.span(), message));
        };
        if let Some(found) = context_state(&parameter.ty) {
            if state.replace(found).is_some() {
                let message = "a tool takes the context once";
                return Err(Error::new(parameter.span(), message));
            }
            passed.push(Passed::Context);
            continue;
        }
        let Pat::Ident(pattern) = &*parameter.pat else {
            let message = "a tool's parameter needs a name: the model fills it in by that name";
            return Err(Error::new(parameter.pat.span(), message));
        };
        let name = pattern.ident.clone();
        passed.push(Passed::Field(name.clone()));
        fields.push(Field {
            // A doc comment can't stay on a function's parameter.
            attributes: std::mem::take(&mut parameter.attrs),
            name,
            kind: (*parameter.ty).clone(),
        });
    }
    Ok(Parameters {
        fields,
        passed,
        state,
    })
}

/// The text of the doc comments among `attributes`, as one string.
fn docs(attributes: &[Attribute]) -> String {
    let lines: Vec<String> = attributes
        .iter()
        .filter_map(|attribute| match &attribute.meta {
            Meta::NameValue(pair) if pair.path.is_ident("doc") => match &pair.value {
                Expr::Lit(literal) => match &literal.lit {
                    Lit::Str(text) => Some(text.value().trim().to_owned()),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        })
        .collect();
    lines.join("\n").trim().to_owned()
}

/// The state type of a parameter that is a `&Context<'_, S>`, or `None` for any other
/// parameter. A `&Context<'_>` has the state `()`.
fn context_state(kind: &Type) -> Option<TokenStream> {
    let Type::Reference(reference) = kind else {
        return None;
    };
    let Type::Path(path) = &*reference.elem else {
        return None;
    };
    let last = path.path.segments.last()?;
    if last.ident != "Context" {
        return None;
    }
    let state = match &last.arguments {
        PathArguments::AngleBracketed(arguments) => {
            arguments.args.iter().find_map(|argument| match argument {
                GenericArgument::Type(state) => Some(quote!(#state)),
                _ => None,
            })
        }
        _ => None,
    };
    Some(state.unwrap_or_else(|| quote!(())))
}

/// Whether the function returns something called `Result`.
fn returns_result(output: &ReturnType) -> bool {
    let ReturnType::Type(_, kind) = output else {
        return false;
    };
    let Type::Path(path) = &**kind else {
        return false;
    };
    path.path
        .segments
        .last()
        .is_some_and(|last| last.ident == "Result")
}
